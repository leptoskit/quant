# Android call context (spec v0.1)

Status: draft. Scope and open questions are listed at the end.

## Goal

When a call rings, show who is calling and what is relevant: past emails, chats, files, calendar items and a suggested way to respond. The feature only reads. It never replaces the Phone app, touches the SIM call, or goes near the call audio.

## How it detects calls without taking over

- **Incoming:** take the call screening role (`CallScreeningService` through `RoleManager.ROLE_CALL_SCREENING`). It is separate from the dialer role, so it sits alongside the default Phone app. It receives the caller's number the moment the phone rings, and it always lets the call through untouched.
- **Outgoing:** the call redirection role (`ROLE_CALL_REDIRECTION`) provides the dialled number before the call connects, and the call goes through unchanged. If that is too invasive, fall back to reading `CallLog` afterwards.
- **Call state** (ringing, answered, ended) comes from `TelephonyCallback` (API 31+), so the overlay appears and disappears at the right times.

## What it shows while the phone rings

1. **Caller:** name and photo from Contacts, falling back to an email signature or a match against chat contacts.
2. **History:** the latest emails (Gmail), chats and shared files with this person, each with its date and a one-line summary.
3. **Calendar:** any event today or upcoming that has this contact as a guest, or mentions their number or name.
4. **Relationship:** whether there has been contact before, how often, when last, and a two or three line summary.
5. **Suggestion:** a short AI note on what they probably want and how to open, built from points 2 to 4.

## Display

- An overlay (`SYSTEM_ALERT_WINDOW`, "display over other apps") while the phone rings, falling back to a heads-up notification with a full-screen intent.
- It stays clear of the in-call screen and the audio path. Tapping it opens the full context card after the call.

## Speed

- Context for frequent and recent contacts is prepared ahead of time and cached on the device, so the card appears in under one second. The AI suggestion fills in a moment later.
- Unknown numbers get a lighter lookup across email and calendar.

## Permissions

All requested at runtime with clear explanations:

- `READ_CONTACTS`, `READ_CALL_LOG`, `READ_PHONE_STATE`.
- The call screening role, and optionally the call redirection role.
- Overlay permission, plus `POST_NOTIFICATIONS` on Android 13+.
- Google sign-in for read-only Gmail and Calendar access.
- If any permission is refused, that piece is left out and nothing breaks.

## Privacy

- Only short snippets are sent to the AI model, never full threads.
- The cache is encrypted and stays on the device (Quant's encrypted local vault), with a per-contact opt-out.
- Calls are never recorded or transcribed.

## Out of scope

Replacing the dialer, recording calls, and iOS (CallKit cannot see cellular calls).

## Open questions

- **Sources for v1:** Contacts, call log, Gmail and Calendar are assumed. Which chat apps count as "chats"? WhatsApp has no read API, so only notification-listener snippets are possible. Are outgoing calls in v1?
- **AI suggestion:** on-device model, or a hosted provider with a cost cap?
- **Distribution:** sideload for personal use, or Play Store? Play restricts `READ_CALL_LOG` and call screening, which changes the design.
- **Target device:** phone model and Android version, which set `minSdk` and the full-screen-intent rules on Android 14+.
- **Google Cloud project:** an OAuth client for read-only Gmail and Calendar, with the app's signing SHA-1.
