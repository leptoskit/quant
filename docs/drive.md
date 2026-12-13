# Selected audio backups to Google Drive

This experimental desktop CLI feature starts off. It adds no recorder, permission,
service or schedule. Use a trusted macOS or Linux machine with Python 3.10+,
a trusted PATH and a running Quant daemon. There is no mobile, Windows, watch
or web control. Existing capture, transcription, phone spool and vault sync
continue independently. This client reads originals after vault ingest via the
same signed client and audited media route as Rewind export. A profile needs
`audio:raw` and enough lookback and byte budget. Do not grant this to an
untrusted client. The feature never reads the rolling buffer.

## Setup and use

1. In a dedicated Google Cloud project enable Drive API v3, configure consent
   and test users as appropriate and create a Desktop OAuth client. Download
   its JSON outside the checkout with owner-only permissions. No client is
   bundled. An organization may block the app. Distribution may require
   additional provider review. Use only trusted client configuration.
2. Create and activate a Python virtual environment, then run
   `python3 -m pip install 'google-auth-oauthlib>=1.2,<2'`.
   Set `QUANT_DRIVE_CLIENT` to the absolute path of the JSON. Do not commit it.
   Build with `cargo build --locked -p quant_cli --bin quant` and use that binary.
3. Run `quant drive enable` (180 days) or `quant drive enable --days 30`.
   Read the disclosure and confirm. Select the intended account in the local
   browser. OAuth uses PKCE, a temporary loopback callback and only
   [drive.file](https://developers.google.com/workspace/drive/api/guides/api-specific-auth).
   Tokens live in process memory only. Each sync needs the browser again.
   No folder picker or broad file listing is needed.
4. Run `quant drive list --from=-1d`. Narrow the time window with
   `--from` and `--to` if needed. Only the newest 500 visible records per query
   are considered. Only saved audio.clip and audio.transcript records with
   attached audio qualify. Select individually with
   `quant drive add --from=-1d RECORD_ID`. This applies to new and old audio.
   Enable alone never selects anything. Get permission from everyone recorded
   for this separate use before queuing. Check `quant drive status`.
5. Run `quant drive sync` regularly. Check the account and the progress of each
   file. Google receives playable original bytes via HTTPS under random names
   in a new private My Drive folder named Quant Audio. No transcript, title,
   vault key or local path goes in the request. Audio can contain embedded
   metadata. This is outside Quant vault encryption. Keep the folder private.
   Google storage quota applies, including trash. On quota, grant or OAuth
   errors fix access or space and rerun sync. Never share provider logs.
6. `quant drive disable` forgets pending selections and pauses all cleanup.
   This cannot undo an upload that reached Google. Inspect Drive manually if
   interrupted. Revoke the app separately in Google account settings.
   Re-enabling with the original account resumes cleanup, applying the chosen
   period to existing verified copies too. Local deletion never deletes a backup.

## Storage and failure behavior

One account per vault on this OS user. The owner-only local queue under
`~/.quant-drive/<vault digest>/` holds sensitive metadata in plaintext including
account, folder and file IDs, timestamps, hashes and statuses. Protect it with
disk encryption. It contains no audio or session URL. Losing the queue loses
deduplication and cleanup authority. Another computer will create a separate
folder. Download or restore files manually from Drive.

The CLI buffers one original in memory via Quant's existing media interface,
then uses [resumable uploads](https://developers.google.com/workspace/drive/api/guides/manage-uploads)
in 4 MiB chunks. GETs retry at most twice. On interruption run sync again.
A preallocated Drive ID lets sync recognize a completed upload or restart
an incomplete transfer from byte zero. Existing objects are never overwritten.
A missing local original or expired grant can prevent retry. Sync stops at
the first provider failure. Changed retention candidates are skipped so other
jobs can proceed. Review status and resolve any failures before continuing.

Retention counts 24-hour days from local checksum verification. Keep system
time accurate. On the next enabled sync at or beyond the boundary Quant
rechecks account, folder, private ownership, object ID, private markers, parent,
name, size, content checksum and version before requesting reversible trash.
Only locally confirmed entries are candidates. No scanning or permanent delete.
Moved, edited or shared objects can require manual management. Drive checks and
mutation are separate requests. Avoid changing files or permissions during sync.
Restore through Drive trash before Google empties it. Restored copies become
user-managed. Offline, disabled or revoked clients cannot enforce a deadline.

## Verification before release

Run `python3 -m unittest discover -s scripts/tests -p test_drive.py` and
`cargo run -p quant_cli --bin quant -- drive --help`.
For authorized manual testing only, use a disposable vault with generated tones
and a sandbox Google account. Confirm no upload at enable, select one of two
fixtures, interrupt sync, retry and compare downloaded SHA-256 and file count.
Check wrong-account refusal, revocation, quota errors and folder sharing.
Exercise expiry using the mock clock in tests. Verify local playback and
transcription survive cleanup and disable. No live provider verification is
implied by the synthetic tests.
