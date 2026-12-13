# Back up selected clips to Google Drive

The native desktop **Clips** tab can copy a saved original to a private **Quant Audio** folder in My Drive. This experimental feature starts off. Connecting never selects recordings. Only playable saved clips in the current list qualify, including kept calls. The rolling buffer, unsaved calls, standalone transcripts, phone spool and historical records outside that list are excluded.

The shared desktop guest and Rust service target Linux, macOS and Windows. Availability of capture varies by platform. There is no mobile, watch, browser, server or command-line backup control. No Python runtime is needed.

## Connect and select

1. In a dedicated Google Cloud project, enable Drive API v3, configure consent and test users, and create a Desktop OAuth client. Keep its downloaded JSON outside the checkout and readable only by your user. Set the environment variable `QUANT_DRIVE_CLIENT` to its absolute path in the environment that launches the desktop host. Restart the host. There is no bundled client. Provider review or organization approval may be required.
2. Connect to the daemon, unlock Quant, then choose **Clips → Connect Google Drive**. Select your intended account in the local browser. Authorization uses PKCE, a temporary loopback callback and only [drive.file](https://developers.google.com/workspace/drive/api/guides/api-specific-auth). Connecting creates or checks the private folder and checks previous backups for expiry. A different account is refused for this vault.
3. Get permission from everyone recorded for this separate use. Choose **Back up original to Drive** under one clip. The service uses the same signed, audited `audio:raw` read as playback. It checks the bytes against the selected media reference. Google receives the original playable audio, including embedded metadata, outside vault encryption. Quant sends a random filename without the local path, title, transcript or vault key. Storage quota applies.
4. Wait for **Verified on Drive**. **Verification pending** means completion is uncertain. Choose **Check now** to reconcile, or retry that clip. Check access, quota and network errors before retrying. Never share provider logs.
5. **Disconnect** cancels work and forgets the access token. Locking, quitting or losing the daemon connection also ends the session. A request already accepted by Google can still complete. Reconnect to reconcile. Revoke access separately in Google account settings.

## Retention and recovery

The default is 180 full days from checksum verification. **Use 30 days** shortens it for all verified copies, including older ones, and checks immediately. **Use 180 days** restores the default for copies still managed by Quant. Keep the system clock accurate.

Quant checks on connection, on period changes, on **Check now**, and for due copies every 15 minutes while the session remains active. A session lasts at most 55 minutes or until the owner unlock expires. Tokens live only in memory. Reconnect periodically. There is no unattended daily job or guaranteed deadline when the app is closed, locked, disconnected, offline or denied access.

Only locally tracked copies in the original private folder are eligible. Quant rechecks ownership, sharing, parent, private markers, name, type, size, SHA-256 and version before requesting reversible Drive trash. Moved, edited or shared items can require manual management. Validation and mutation are separate requests. Avoid changes during a check. Restore through Drive trash before Google empties it. Restored copies are user-managed. Quant never deletes local audio during backup or retention. Removing a local clip does not remove its backup.

The private desktop identity directory holds a plaintext per-vault history file named `drive-<vault digest>.json` containing account and object identifiers, clip IDs, checksums, verification times and retention state. Protect the directory with OS permissions and disk encryption. Losing it or using another computer loses deduplication and cleanup authority. No audio, session URL or token is stored there. One original is buffered in memory. [Resumable transfers](https://developers.google.com/workspace/drive/api/guides/manage-uploads) use 4 MiB chunks and probe uncertain writes. After a restart, an incomplete transfer can start from zero with the same preallocated ID. A completed object is verified without uploading again.

## Verification

Run `cargo test --locked -p quant_app -p quant_model -p quant_service`. The Clips harness drives the actual controls. The synthetic provider checks partial writes, lost completion, checksum verification, changed objects, account mismatch and retention without Google credentials.

Before release, separately verify packaged browser callbacks on each supported OS, interrupted upload and download checksum with disposable generated audio, quota and revocation failures, private permissions, restore and unchanged local playback. Use a separately authorized sandbox account only.
