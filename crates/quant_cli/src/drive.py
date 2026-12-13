"""Opt-in backup of individually selected originals. Embedded by quant drive."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time
from urllib.parse import urlsplit

SCOPE = "https://www.googleapis.com/auth/drive.file"
API = "https://www.googleapis.com/drive/v3"
UPLOAD = "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable"
FOLDER = "application/vnd.google-apps.folder"
FIELDS = ("id,name,ownedByMe,shared,trashed,parents,mimeType,appProperties,"
          "version,size,sha256Checksum")
CHUNK = 4 * 1024 * 1024
DAY = 86400


class Stop(Exception):
    """Safe diagnostic. Never display provider bodies, URLs or credentials."""


class Skip(Stop):
    """A changed file must not block unrelated backups."""


def require(condition, reason):
    if not condition:
        raise Stop(reason)


class Drive:
    def __init__(self, session, token):
        self.session = session
        self.headers = {"Authorization": "Bearer " + token}
        self.account = self.request(
            "GET", API + "/about", params={"fields": "user(permissionId)"}
        ).json()["user"]["permissionId"]
        require(self.account, "Cannot identify the Google account.")

    def request(self, method, url, accepted=(200,), **kwargs):
        # Chunk PUTs and mutations have uncertain outcomes on timeout. Reconcile
        # by preallocated object ID on the next sync instead of replaying them.
        for attempt in range(3 if method == "GET" else 1):
            try:
                response = self.session.request(
                    method, url, timeout=(10, 60), allow_redirects=False,
                    headers={**self.headers, **kwargs.get("headers", {})},
                    **{k: v for k, v in kwargs.items() if k != "headers"})
            except OSError:
                reason = "Network failure. Run sync again."
            else:
                status = response.status_code
                if status in accepted:
                    return response
                if status == 401:
                    raise Stop("Authorization expired or revoked. Reauthorize on sync.")
                if status == 403:
                    raise Stop("Drive denied access. Check storage quota and permissions.")
                if status == 429 or status >= 500:
                    if "Retry-After" in response.headers:
                        raise Stop("Drive requested a pause. Retry later.")
                    reason = "Drive busy or rate limited. Retry later."
                else:
                    raise Stop(f"Drive HTTP {status}. Check access and retry sync.")
            if method == "GET" and attempt < 2:
                time.sleep(2 ** attempt)
        raise Stop(reason)

    def allocate(self):
        return self.request("GET", API + "/files/generateIds").json()["ids"][0]

    def get(self, key):
        reply = self.request("GET", API + "/files/" + key, (200, 404),
                             params={"fields": FIELDS})
        return reply.json() if reply.status_code == 200 else None

    def folder(self, marker):
        key = self.allocate()
        return self.request("POST", API + "/files", params={"fields": FIELDS}, json={
            "id": key, "name": "Quant Audio", "mimeType": FOLDER,
            "appProperties": {"quantFolder": marker},
        }).json()

    def upload(self, metadata, data, progress):
        reply = self.request("POST", UPLOAD, json=metadata, headers={
            "X-Upload-Content-Type": metadata["mimeType"],
            "X-Upload-Content-Length": str(len(data)),
        })
        url = reply.headers["Location"]
        parts = urlsplit(url)
        require(parts.scheme == "https" and parts.netloc == "www.googleapis.com"
                and parts.path == "/upload/drive/v3/files", "Unexpected upload endpoint.")
        offset = 0
        while offset < len(data):
            end = min(offset + CHUNK, len(data))
            reply = self.request("PUT", url, (200, 201, 308), data=data[offset:end],
                                 headers={"Content-Type": metadata["mimeType"],
                                          "Content-Range":
                                          f"bytes {offset}-{end - 1}/{len(data)}"})
            if reply.status_code != 308:
                require(end == len(data) and reply.json()["id"] == metadata["id"],
                        "Unexpected upload completion.")
                progress(end)
                return
            require(reply.headers.get("Range") == f"bytes=0-{end - 1}",
                    "Incomplete chunk. Retry sync.")
            progress(end)
            offset = end
        raise Stop("Upload unconfirmed. Retry sync.")

    def trash(self, key):
        result = self.request("PATCH", API + "/files/" + key,
                              params={"fields": "id,trashed"}, json={"trashed": True}).json()
        require(result.get("id") == key and result.get("trashed") is True,
                "Trash unconfirmed. Check Drive.")


def connect():
    try:
        import requests
        from google_auth_oauthlib.flow import InstalledAppFlow
    except ImportError:
        raise Stop("Install google-auth-oauthlib in a venv. See docs/drive.md.") from None
    config = os.environ.get("QUANT_DRIVE_CLIENT")
    require(config and Path(config).is_file(), "Set QUANT_DRIVE_CLIENT. See docs/drive.md.")
    flow = InstalledAppFlow.from_client_secrets_file(
        config, scopes=[SCOPE], autogenerate_code_verifier=True)
    credentials = flow.run_local_server(
        host="127.0.0.1", port=0, timeout_seconds=180, access_type="online",
        prompt="select_account", authorization_prompt_message=None)
    session = requests.Session()
    session.trust_env = False
    return Drive(session, credentials.token)


def private(obj, key, name, mime, props):
    require(obj and obj.get("id") == key and obj.get("ownedByMe") is True
            and obj.get("shared") is False and obj.get("trashed") is False
            and obj.get("name") == name and obj.get("mimeType") == mime
            and obj.get("appProperties") == props,
            "Missing, shared or changed Drive object. Skipped.")


def check_folder(drive, state):
    require(drive.account == state["account"], "Wrong Google account. No sync.")
    folder = drive.get(state["folder"])
    private(folder, state["folder"], "Quant Audio", FOLDER,
            {"quantFolder": state["marker"]})
    require(folder.get("parents") == state["parents"] and len(state["parents"]) == 1,
            "Backup folder moved. Skipped.")


def metadata(state, job):
    mime = job["media"]["mime"]
    ext = {"audio/mp4": ".m4a", "audio/wav": ".wav", "audio/x-wav": ".wav",
           "audio/mpeg": ".mp3", "audio/aac": ".aac"}.get(mime, ".audio")
    return {"id": job["remote"], "parents": [state["folder"]],
            "mimeType": mime, "name": job["nonce"] + ext,
            "appProperties": {"quantAudio": job["nonce"], "folder": state["marker"]}}


def verified(obj, state, job):
    meta = metadata(state, job)
    private(obj, meta["id"], meta["name"], meta["mimeType"], meta["appProperties"])
    require(obj.get("parents") == meta["parents"]
            and obj.get("size") == str(job["media"]["size"])
            and job.get("digest") and obj.get("sha256Checksum") == job["digest"]
            and obj.get("version"), "Incomplete or changed backup. Skipped.")
    return obj["version"]


def sync_one(drive, state, job, read, save, now):
    if job.get("trashed"):
        return
    confirmed = job.get("confirmed")
    if confirmed is not None and now < confirmed + state["days"] * DAY:
        return
    check_folder(drive, state)
    if confirmed is not None:
        obj = drive.get(job["remote"])
        try:
            require(verified(obj, state, job) == job["version"], "Edited backup. Skipped.")
        except Stop as error:
            raise Skip(str(error)) from None
        drive.trash(job["remote"])
        job.update(trashed=True, status="in Drive trash")
        save()
        return

    if "remote" not in job:
        job["remote"] = drive.allocate()
        save()
    obj = drive.get(job["remote"])
    if obj is None:
        data = read(job)
        require(len(data) == job["media"]["size"] > 0, "Local audio unavailable.")
        job["digest"] = hashlib.sha256(data).hexdigest()
        save()

        def progress(count):
            job["status"] = f'{count}/{len(data)} bytes'
            print(job["id"], job["status"], flush=True)
            save()

        check_folder(drive, state)
        drive.upload(metadata(state, job), data, progress)
        obj = drive.get(job["remote"])
    version = verified(obj, state, job)
    job.update(confirmed=time.time(), version=version, status="verified")
    save()


def enqueue(state, entries, ids):
    require(state.get("enabled"), "Enable Drive backup first.")
    selected = {entry["id"]: entry for entry in entries if entry["id"] in ids}
    require(set(selected) == set(ids), "Selection unavailable. Check list and audio:raw.")
    for key, entry in selected.items():
        if key not in state["jobs"]:
            state["jobs"][key] = dict(entry, nonce=secrets.token_hex(16), status="queued")


def sync(state, drive, read, save):
    require(state.get("enabled"), "Backup disabled.")
    check_folder(drive, state)
    skipped = False
    for job in state["jobs"].values():
        try:
            sync_one(drive, state, job, read, save, time.time())
        except Stop as error:
            job["status"] = str(error)
            save()
            print(job["id"], job["status"])
            if isinstance(error, Skip):
                skipped = True
                continue
            raise
        print(job["id"], job["status"])
    if skipped:
        raise Stop("Review skipped files in status. No changes made to those files.")


def main():
    parser = argparse.ArgumentParser(
        prog="quant drive", description="Private Drive copies of selected audio only. "
        "Run sync to upload and move expired copies to Drive trash. See docs/drive.md.")
    actions = parser.add_subparsers(dest="action", required=True)
    enable = actions.add_parser("enable", help="authorize a private folder, no audio sent")
    enable.add_argument("--days", type=int, default=180, choices=[30, 180])
    for name in ["list", "add"]:
        action = actions.add_parser(name, help="show or queue original audio (audio:raw)")
        action.add_argument("--from", dest="start", default="-7d")
        action.add_argument("--to", default="now")
        if name == "add":
            action.add_argument("ids", nargs="+")
    actions.add_parser("status", help="show local queue and retention")
    actions.add_parser("disable", help="cancel pending jobs and pause cleanup")
    actions.add_parser("sync", help="authorize, upload queued audio and trash due backups")
    args = parser.parse_args(sys.argv[2:])
    require(os.name == "posix", "Drive backup currently supports macOS and Linux.")
    import fcntl

    def source(*options):
        result = subprocess.run([sys.argv[1], "drive-source", *options],
                                stdout=subprocess.PIPE, check=False)
        require(result.returncode == 0, "Check daemon, profile, audio:raw and local media.")
        return result.stdout

    vault = source().decode().strip()
    require(vault, "No vault identity.")

    def entries():
        return json.loads(source("--vault-id", vault, "--from", args.start, "--to", args.to))

    def read(job):
        return source("--vault-id", vault, "--from", job["start"], "--record", job["id"],
                      "--hash", job["media"]["hash"])

    if args.action == "list":
        for entry in entries():
            print(entry["id"], entry["start"], entry["media"]["size"], "bytes")
        print("Newest 500 records in range. Missing originals? Check audio:raw or narrow range.")
        return

    os.umask(0o077)
    folder = Path.home() / ".quant-drive" / hashlib.sha256(vault.encode()).hexdigest()
    folder.mkdir(parents=True, exist_ok=True)
    lock = (folder / "lock").open("a")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        raise Stop("Another Drive command is running.") from None
    path = folder / "queue.json"
    state = json.loads(path.read_bytes()) if path.exists() else {}

    def save():
        temp = path.with_suffix(".tmp")
        with temp.open("w") as out:
            json.dump(state, out)
            out.flush()
            os.fsync(out.fileno())
        temp.replace(path)
        fd = os.open(folder, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)

    if args.action == "enable":
        print("Only add recordings everyone has agreed to share with Google. "
              "Drive receives playable originals and uses your storage quota. "
              f"Sync moves verified backups to Drive trash after {args.days} days. "
              "Local originals stay untouched. Disabling stops uploads and cleanup.")
        require(input("Type ENABLE to agree: ") == "ENABLE", "Cancelled.")
        drive = connect()
        if state:
            check_folder(drive, state)
        else:
            marker = secrets.token_hex(16)
            obj = drive.folder(marker)
            state.update(account=drive.account, folder=obj["id"], marker=marker,
                         parents=obj.get("parents", []), jobs={})
            check_folder(drive, state)
        state.update(enabled=True, days=args.days)
        save()
    elif args.action == "disable" and state:
        state["enabled"] = False
        state["jobs"] = {k: j for k, j in state["jobs"].items() if "confirmed" in j}
        save()
        print("Pending selections cancelled. Drive copies remain. Cleanup paused.")
    elif args.action == "add":
        require(state.get("enabled"), "Enable Drive backup first.")
        enqueue(state, entries(), args.ids)
        save()
    elif args.action == "sync":
        require(state.get("enabled"), "Enable Drive backup first.")
        sync(state, connect(), read, save)
        return
    print("Enabled" if state.get("enabled") else "Disabled")
    if state:
        print("Account ending", state["account"][-6:], "| Trash after", state["days"],
              "days from verification on the next enabled sync.")
        for job in state["jobs"].values():
            print(job["id"], job["status"])


if __name__ == "__main__":
    try:
        main()
    except Stop as error:
        sys.exit(str(error))
    except Exception:
        sys.exit("Drive command failed. Check OAuth configuration, browser and local queue.")
