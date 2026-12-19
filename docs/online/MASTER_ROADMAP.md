# PC Time Tracker — Online System Master Roadmap

1. Auth & Gmail-linked Account (DONE: OTP signup, OTP sign-in, password reset, email change, security alerts)
2. Schema v2 Social & Privacy Backend (docs/online/schema_v2_social.sql)
   - Fixes raw presence privacy leak & locks profiles UPDATE to editable columns
   - Bridges local hex device_id -> Postgres UUID via register_device()
   - Adds bio, custom_status/emoji/expiry, accent_color, invisible_mode, share_status_note, share_streak
   - Adds private friend_notes (Discord-style notes + pinned friends) & synced user_notes
   - Adds mutual blocking, DST-safe daily total clamping, 2-min stale offline detection, auto-accept mutual friend requests
   - Adds clear_my_online_data() & get_my_profile() RPCs
3. In-App Friends / Online Tab + Live Presence Heartbeat + Daily Totals Sync (src/social.rs)
4. Privacy Center + Local App Redaction Blocklist + Go Invisible / Pause Sharing
5. Personal Cloud-Synced Notes (linked to your Gmail-authenticated account)
6. Realtime Presence, Friend Codes, Leaderboards, Optional Public Web Profile Page, Optional Google OAuth / Weekly Email Digest
7. Direct Messaging / Chat (LAST — strictly after Phases 2-6 are stable)