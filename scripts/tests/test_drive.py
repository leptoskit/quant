"""Synthetic originals and in-memory Drive only. No network or Google SDK."""

import copy
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("drive", ROOT / "crates/quant_cli/src/drive.py")
drive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(drive)

DATA = b"RIFF-synthetic-original"
ENTRY = {"id": "record", "media": {"size": len(DATA), "mime": "audio/wav"}}
PRIVATE = dict(ownedByMe=True, shared=False, trashed=False)


class Fake:
    account = "alice"

    def __init__(self):
        self.objects = {"folder": dict(PRIVATE, id="folder", name="Quant Audio",
                                       parents=["root"], mimeType=drive.FOLDER,
                                       appProperties={"quantFolder": "marker"})}
        self.trash = Mock()
        self.allocate = Mock(return_value="file")
        self.sent = []

    def get(self, key):
        return self.objects.get(key)

    def upload(self, meta, data, progress):
        self.sent.append(data)
        self.objects["file"] = dict(meta, **PRIVATE, size=str(len(data)), version="1",
                                    sha256Checksum=drive.hashlib.sha256(data).hexdigest())
        progress(len(data))


class Backup(unittest.TestCase):
    def setUp(self):
        self.api = Fake()
        self.state = dict(enabled=True, account="alice", folder="folder", parents=["root"],
                          marker="marker", jobs={}, days=180)
        self.read = Mock(return_value=DATA)
        self.saved = []
        drive.enqueue(self.state, [ENTRY, dict(ENTRY, id="earlier")], ["record"])
        self.job = self.state["jobs"]["record"]

    def sync(self, now=100):
        with patch.object(drive.time, "time", return_value=now):
            drive.sync(self.state, self.api, self.read,
                       lambda: self.saved.append(copy.deepcopy(self.state)))

    def test_selection_and_retention(self):
        self.sync()
        self.assertEqual(self.api.sent, [DATA])
        self.assertEqual(self.saved[0]["jobs"]["record"]["remote"], "file")
        drive.enqueue(self.state, [ENTRY], ["record"])
        self.sync(100 + 180 * drive.DAY - 1)
        self.api.trash.assert_not_called()
        self.sync(100 + 180 * drive.DAY)
        self.sync(100 + 181 * drive.DAY)
        self.api.trash.assert_called_once_with("file")
        self.read.assert_called_once()

    def test_disabled_and_wrong_account(self):
        self.state["enabled"] = False
        with self.assertRaises(drive.Stop):
            self.sync()
        self.state["enabled"] = True
        self.api.account = "bob"
        with self.assertRaises(drive.Stop):
            self.sync()
        self.read.assert_not_called()

    def test_lost_response_reconciles_same_object(self):
        upload = self.api.upload

        def lost(*args):
            upload(*args)
            raise drive.Stop("lost response")

        self.api.upload = lost
        with self.assertRaises(drive.Stop):
            self.sync()
        self.assertNotIn("confirmed", self.job)
        self.sync()
        self.assertIn("confirmed", self.job)
        self.api.allocate.assert_called_once()
        self.assertEqual(self.api.sent, [DATA])

    def test_partial_never_expires(self):
        self.api.objects["file"] = dict(PRIVATE, size="1")
        for now in (100, 999 * drive.DAY):
            with self.assertRaises(drive.Stop):
                self.sync(now)
        self.assertNotIn("confirmed", self.job)
        self.api.trash.assert_not_called()

    def test_fail_closed(self):
        self.sync()
        self.state["days"] = 30
        for key, change in [
            ("folder", dict(shared=True)), ("folder", dict(parents=["other"])),
            ("folder", dict(appProperties={})), ("file", dict(ownedByMe=False)),
            ("file", dict(version="2")), ("file", dict(sha256Checksum="other")),
            ("file", dict(name="mine")), ("file", dict(parents=["other"])),
            ("file", dict(appProperties={})), ("file", dict(id="copy")),
        ]:
            with self.subTest(change=change), patch.dict(self.api.objects[key], change):
                with self.assertRaises(drive.Stop):
                    self.sync(100 + 30 * drive.DAY)
        self.api.account = "bob"
        with self.assertRaises(drive.Stop):
            self.sync(100 + 30 * drive.DAY)
        self.api.trash.assert_not_called()

    def test_revocation_quota_and_bounded_retry(self):
        for code, expected in [(401, 1), (403, 1), (429, 3), (503, 3)]:
            session = Mock()
            session.request.return_value = Mock(status_code=code, headers={})
            with patch.object(drive.time, "sleep"), self.assertRaises(drive.Stop):
                drive.Drive(session, "fake-token")
            self.assertEqual(session.request.call_count, expected)

    def test_resumable_put(self):
        session = Mock()
        session.request.side_effect = [
            Mock(status_code=200, **{"json.return_value": {"user": {"permissionId": "a"}}}),
            Mock(status_code=200, headers={"Location": drive.UPLOAD + "&upload_id=fake"}),
            Mock(status_code=308, headers={"Range": "bytes=0-3"}),
            Mock(status_code=200, **{"json.return_value": {"id": "file"}}),
        ]
        progress = []
        with patch.object(drive, "CHUNK", 4):
            drive.Drive(session, "fake").upload({"id": "file", "mimeType": "audio/wav"},
                                                b"123456", progress.append)
        self.assertEqual(progress, [4, 6])
        self.assertEqual(session.request.call_args.kwargs["data"], b"56")
