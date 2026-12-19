# Online layer - architecture, free hosting, and integration

Status: design and schema only. Nothing here is deployed or compiled yet.
Verified so far: none. The schema must be run and tested (section 9) before the app uses it.

## 1. Where it can run for free (checked against what I know; confirm current limits on each site)

| Option | Cost | Always on | Your data | Best use |
|---|---|---|---|---|
| Supabase free project | $0 | Yes, but free projects pause after a period with no activity | Hosted; Postgres with row-level security | Recommended: accounts, data, live status |
| Firebase Spark plan | $0 with quotas | Yes | Hosted; Firestore with security rules | Alternative if you prefer no SQL |
| Neon or Turso free database + your own small API | $0 | Depends on where the API runs | Hosted | More code to write, more control |
| Your own PC, PocketBase, plus a Cloudflare Tunnel | $0 | Only while the PC is on | Stays on your PC | Testing, and a "home" mode for friends |
| Oracle Cloud "Always Free" virtual machine | $0 within limits; signup needs a card | Yes | On the VM you run | Full control later, more administration |

What I recommend: Supabase for the real system. It gives you accounts, password hashing, email
confirmation, Postgres, and row-level security in one free project. Your own PC is useful for
developing and testing, but not as the main server: friends can only see you while it is on, and
exposing a home connection needs careful setup.

Caveats to know before you rely on any free tier:
- Free projects can pause when unused. Plan a "wake up" step, and do not treat it as always on.
- Free tiers usually have no automatic backups. Keep your local export (phase 1) as your backup.
- Limits change. Check the pricing page of the provider before you depend on a number.

## 2. What goes where

- Accounts and passwords: the provider's auth service. We never store or see a password. It is
  hashed with a salted, slow algorithm on the server.
- Profiles, devices, daily totals, presence, friendships: Postgres tables with row-level security
  (see schema.sql). The database itself enforces who can read what, so a modified app cannot read
  other people's private data.
- Local data: your SQLite database stays the source of truth on each PC. The online layer copies
  summaries to the cloud. It never replaces your history.

## 3. Sync design

Totals (what friends see as "time this week"):
- Each PC keeps its own rows: one per device and day, with games and apps seconds.
- The app uploads the last seven days of its own rows every five minutes while online, on exit, and
  after the PC wakes. Uploads are idempotent: sending the same row twice changes nothing.
- Two PCs never overwrite each other, because each has its own device rows. A friend's week total is
  the sum across that friend's devices.
- A row is only ever written by the device it belongs to (enforced by row-level security).
- Offline: the upload is skipped and retried on the next cycle. Nothing is lost, because the local
  database still has the full history.

Live status (what friends see as "playing now"):
- One presence row per user. The app sends a heartbeat every 60 seconds, and sends an immediate
  update when the program changes (debounced by five seconds, so alt-tabbing does not spam the server).
- The server sets updated_at. A status older than three minutes is shown as offline, so a crashed
  app or lost connection cannot show someone as playing forever.
- Friends poll their friends' status every 20 seconds in phase 2. Realtime push (websocket) is an
  upgrade for phase 3, not a requirement.

Clocks and days:
- Presence timestamps come from the server, not from the PC.
- Daily totals are keyed by the PC's local date, because that is how people think about "today".
  Crossing midnight is handled by the local database, which already splits days.

## 4. Privacy model (defaults are the most private)

- Profile visibility: private (default), friends, or public. Usernames are only searchable through
  find_user_id, which returns an id and nothing else.
- Share switches, all off by default: totals, live presence, and program names. Each switch is
  independent.
- What is never uploaded: window titles, file paths, URLs, keystrokes, screenshots.
- Program names are only uploaded when the owner turns that switch on. Game names need the presence
  switch and the program-name switch.
- Owners can delete their account. The cascade removes devices, totals, presence, and friendships.
- Logs on the server contain route, status, and duration only, never usernames or program names.

## 5. Accounts and security checklist

Accounts:
- Passwords: at least 12 characters, enforced in the sign-up form and the provider's settings.
- Email confirmation on. Sign-in rate limits on (provider default; keep them on).
- A leaked-password check when your provider offers it.

Tokens on the PC:
- The app stores the refresh token in Windows Credential Manager (the `keyring` crate), never in
  usage.db or a config file.
- Sign-out revokes the session on the server and deletes the local token.
- The access token is short-lived and refreshed silently. It is never written to a log.

Keys:
- The project URL and the anon (public) key go in the app. Both are meant to be public, because
  row-level security does the protecting.
- The service-role key never goes in the app, never goes in git, and never appears in a log.

Transport and input:
- HTTPS only, with certificate checks on (the default in the HTTP library).
- Every field is validated in the database (check constraints) and in the app before sending.
- Upload size limits. The app sends at most seven day rows per upload.

Abuse and cheating:
- A modified app can report false time. Accept it as a limit of a friends app. The database caps
  each device-day at 24 hours, and you can flag impossible patterns later.
- Friend requests are rate-limited (provider or database trigger in phase 4).
- Blocking and reporting arrive in phase 4.

Maintenance:
- Run `cargo audit` once a month on the app's dependencies.
- Keep the schema in git. Every change is a new numbered migration file, never an edit to an old one.

## 6. Client integration (Rust, what gets added)

Crates (none added yet; each is a deliberate choice):
- `ureq` with rustls: a small blocking HTTP client. It fits the app's existing background threads.
- `serde` and `serde_json`: request and response bodies.
- `keyring`: Windows Credential Manager for the refresh token.

Modules (new):
- `online/config.rs`: project URL and anon key, read from a config file in %APPDATA%.
- `online/auth.rs`: sign up, sign in, refresh, sign out.
- `online/api.rs`: the few HTTP calls (profile, devices, totals upsert, presence upsert, friend lists).
- `online/sync.rs`: builds the seven-day payload from usage.db and uploads it. Runs on a background
  thread with a bounded retry and backoff.
- `online/presence.rs`: heartbeat and immediate updates from the tracker's current program.
- UI: an Account tab (sign in, privacy switches, friends, requests), with every network call on a
  background job, as in the rest of the app.

Rules carried over from the app's standards (prompt v8): no network on the UI thread, every job
reports success or failure to the user, and every failure can be retried.

## 7. Phases and stop points

- Phase 0 (you): create the Supabase project, run schema.sql on a test project, and answer the
  questions in section 10. Stop here until you confirm.
- Phase 1 (me, after phase 0): local export of the seven-day payload to a JSON file (no network).
  Owner test: the file matches the History page.
- Phase 2: sign up, sign in, sign out, and the Account tab. Test with two accounts on two PCs.
- Phase 3: upload totals, friends list, and seeing a friend's week total, with privacy checks.
  Owner test: each share switch changes what the other account sees.
- Phase 4: presence heartbeat and "playing now" for friends. Owner test: start a game on one PC,
  see it on the other within a minute, then close the game and see it go idle within three minutes.
- Phase 5: hardening (blocking, reporting, rate limits, backups, a restore test), then optional realtime.

## 8. Phase 0 steps for you (no money needed)

1. Go to supabase.com, create an account, and create a new project (choose the region closest to you).
2. Open the SQL editor, paste the whole of docs/online/schema.sql, and run it on this new project.
   Run it once. If an error appears, copy the first error line to me.
3. Open Authentication, then Providers, and keep email sign-up on. Turn on email confirmation.
   Set the minimum password length to 12 if the setting is there.
4. Open Project Settings, then API, and copy the Project URL and the anon public key. Keep them
   for phase 2. Do not copy the service_role key anywhere.

## 9. How to test the schema (before any app code uses it)

On the test project, in the SQL editor, create two test accounts through the Authentication page
(use two email addresses you control). Then check:
- Account A cannot read account B's devices or totals unless B turns on share totals, and B's
  profile visibility is friends and they are friends.
- Account C (not a friend) sees nothing about A except public profiles.
- Account A cannot insert a daily total for a device that belongs to account B.
- Deleting account A removes its rows from every table.
Write these checks as SQL in docs/online/tests.sql when we start phase 2, so they can be rerun.

## 10. Questions before phase 1

1. Do you want to use Supabase (free), or prefer Firebase, or your own PC for testing only?
2. How many people will use it? (Roughly five friends, or a larger public group?)
3. By default, should program names stay private? (Recommended: yes.)
4. Do you need friends to see "playing now" 24 hours a day, or is "in the last hour" enough?
5. Will the app ever run on a second PC or laptop? (The design already supports it.)
