-- PC Time Tracker - online layer, schema v1
-- Target: Supabase (PostgreSQL 15+). Run once in the Supabase SQL editor.
-- STATUS: written, NOT yet executed. Test it on a throwaway project first (see docs/online/ARCHITECTURE.md, section 9).
-- Principles: every table has Row Level Security (RLS) enabled; the default answer is "no access";
-- privacy is off until a user turns a share switch on.

-- ------------------------------------------------------------------ 1. profiles
create table if not exists public.profiles (
  id uuid primary key references auth.users (id) on delete cascade,
  username text not null unique check (username ~ '^[a-z0-9_]{3,20}$'),
  display_name text not null default '' check (char_length(display_name) <= 40),
  created_at timestamptz not null default now(),
  profile_visibility text not null default 'private'
    check (profile_visibility in ('private', 'friends', 'public')),
  share_totals boolean not null default false,        -- daily game and app totals
  share_presence boolean not null default false,      -- live "playing now" status
  share_program_names boolean not null default false  -- program names inside presence
);

-- ------------------------------------------------------------------ 2. devices
create table if not exists public.devices (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references auth.users (id) on delete cascade,
  name text not null check (char_length(name) between 1 and 60),
  created_at timestamptz not null default now(),
  last_seen_at timestamptz
);
create index if not exists devices_user_idx on public.devices (user_id);

-- ------------------------------------------------------------------ 3. daily totals (one row per device and day)
create table if not exists public.daily_totals (
  user_id uuid not null references auth.users (id) on delete cascade,
  device_id uuid not null references public.devices (id) on delete cascade,
  day date not null,
  games_seconds integer not null default 0 check (games_seconds between 0 and 86400),
  apps_seconds integer not null default 0 check (apps_seconds between 0 and 86400),
  updated_at timestamptz not null default now(),
  primary key (user_id, device_id, day),
  check (games_seconds + apps_seconds <= 86400)
);
create index if not exists daily_totals_user_day_idx on public.daily_totals (user_id, day);

-- ------------------------------------------------------------------ 4. presence (one row per user)
create table if not exists public.presence (
  user_id uuid primary key references auth.users (id) on delete cascade,
  device_id uuid references public.devices (id) on delete set null,
  state text not null check (state in ('playing', 'using', 'idle', 'offline')),
  program_name text check (program_name is null or char_length(program_name) <= 120),
  category text check (category in ('game', 'app')),
  started_at timestamptz,
  updated_at timestamptz not null default now()
);

-- The server sets updated_at, so a client with a wrong clock cannot fake "live".
create or replace function public.touch_updated_at()
returns trigger language plpgsql as $$
begin
  new.updated_at := now();
  return new;
end;
$$;

drop trigger if exists presence_touch on public.presence;
create trigger presence_touch
  before insert or update on public.presence
  for each row execute function public.touch_updated_at();

-- ------------------------------------------------------------------ 5. friendships
create table if not exists public.friendships (
  requester_id uuid not null references auth.users (id) on delete cascade,
  addressee_id uuid not null references auth.users (id) on delete cascade,
  status text not null check (status in ('pending', 'accepted', 'blocked')),
  created_at timestamptz not null default now(),
  primary key (requester_id, addressee_id),
  check (requester_id <> addressee_id)
);
create index if not exists friendships_addressee_idx on public.friendships (addressee_id);

-- ------------------------------------------------------------------ 6. helper functions
-- True when the two users have an accepted friendship in either direction.
create or replace function public.are_friends(a uuid, b uuid)
returns boolean language sql stable security definer set search_path = public as $$
  select exists (
    select 1 from public.friendships f
    where f.status = 'accepted'
      and ((f.requester_id = a and f.addressee_id = b)
        or (f.requester_id = b and f.addressee_id = a))
  );
$$;

-- True when the signed-in user may see this owner's shared data (their own, a public profile,
-- or a friend's profile with friends visibility). The share switches are checked by each table.
create or replace function public.can_see(owner uuid)
returns boolean language sql stable security definer set search_path = public as $$
  select auth.uid() = owner
      or exists (
        select 1 from public.profiles p
        where p.id = owner
          and (p.profile_visibility = 'public'
            or (p.profile_visibility = 'friends' and public.are_friends(auth.uid(), owner)))
      );
$$;

-- Lets someone send a friend request by username without seeing a private profile.
-- Returns only the id, and only for a username that exists.
create or replace function public.find_user_id(p_username text)
returns uuid language sql stable security definer set search_path = public as $$
  select id from public.profiles where username = lower(p_username);
$$;

-- Creates a profile automatically when an account signs up. The username comes from sign-up metadata.
create or replace function public.handle_new_user()
returns trigger language plpgsql security definer set search_path = public as $$
begin
  insert into public.profiles (id, username, display_name)
  values (
    new.id,
    lower(new.raw_user_meta_data ->> 'username'),
    coalesce(new.raw_user_meta_data ->> 'display_name', '')
  );
  return new;
end;
$$;

drop trigger if exists on_auth_user_created on auth.users;
create trigger on_auth_user_created
  after insert on auth.users
  for each row execute function public.handle_new_user();

-- ------------------------------------------------------------------ 7. presence without private program names
-- Friends see the state, and the program name only when the owner shares it. Owners always see their own.
create or replace view public.presence_public with (security_invoker = true) as
select
  pr.user_id,
  pr.state,
  case when p.share_program_names or pr.user_id = auth.uid() then pr.program_name end as program_name,
  pr.category,
  pr.started_at,
  pr.updated_at
from public.presence pr
join public.profiles p on p.id = pr.user_id;

-- ------------------------------------------------------------------ 8. Row Level Security
alter table public.profiles enable row level security;
alter table public.devices enable row level security;
alter table public.daily_totals enable row level security;
alter table public.presence enable row level security;
alter table public.friendships enable row level security;

-- profiles: visible only when visibility allows; each user edits only their own row
drop policy if exists profiles_select on public.profiles;
create policy profiles_select on public.profiles
  for select using (public.can_see(id));
drop policy if exists profiles_update_own on public.profiles;
create policy profiles_update_own on public.profiles
  for update using (id = auth.uid()) with check (id = auth.uid());

-- devices: fully private to the owner
drop policy if exists devices_own on public.devices;
create policy devices_own on public.devices
  for all using (user_id = auth.uid()) with check (user_id = auth.uid());

-- daily_totals: owner always; others only when the owner shares totals and the owner's visibility allows
drop policy if exists totals_select on public.daily_totals;
create policy totals_select on public.daily_totals
  for select using (
    user_id = auth.uid()
    or (
      public.can_see(user_id)
      and exists (select 1 from public.profiles p where p.id = daily_totals.user_id and p.share_totals)
    )
  );
drop policy if exists totals_write_own_device on public.daily_totals;
create policy totals_write_own_device on public.daily_totals
  for all using (user_id = auth.uid())
  with check (
    user_id = auth.uid()
    and exists (select 1 from public.devices d where d.id = device_id and d.user_id = auth.uid())
  );

-- presence: owner always; others only when the owner shares presence and visibility allows.
-- Friends read it through presence_public, which hides the program name unless shared.
drop policy if exists presence_select on public.presence;
create policy presence_select on public.presence
  for select using (
    user_id = auth.uid()
    or (
      public.can_see(user_id)
      and exists (select 1 from public.profiles p where p.id = presence.user_id and p.share_presence)
    )
  );
drop policy if exists presence_write_own on public.presence;
create policy presence_write_own on public.presence
  for all using (user_id = auth.uid()) with check (user_id = auth.uid());

-- friendships: both sides can see a row. A request can only be created as the requester.
-- Only the addressee can accept. Either side can remove the row.
drop policy if exists friendships_select on public.friendships;
create policy friendships_select on public.friendships
  for select using (requester_id = auth.uid() or addressee_id = auth.uid());
drop policy if exists friendships_request on public.friendships;
create policy friendships_request on public.friendships
  for insert with check (requester_id = auth.uid() and status = 'pending');
drop policy if exists friendships_accept on public.friendships;
create policy friendships_accept on public.friendships
  for update using (addressee_id = auth.uid())
  with check (addressee_id = auth.uid() and status = 'accepted');
drop policy if exists friendships_remove on public.friendships;
create policy friendships_remove on public.friendships
  for delete using (requester_id = auth.uid() or addressee_id = auth.uid());

-- ------------------------------------------------------------------ 9. optional: live updates
-- Run only when you start using realtime (Phase 3). Ignore the error if it already exists.
-- alter publication supabase_realtime add table public.presence;

-- ------------------------------------------------------------------ 10. explicit API permissions
-- Needed because "Grant API access to new tables automatically" is left unchecked.
-- Anonymous users (not signed in) get no table permissions at all. Signed-in users still face RLS.
revoke all on public.profiles, public.devices, public.daily_totals, public.presence, public.friendships from anon;

grant select, update on public.profiles to authenticated;
grant select, insert, update, delete on public.devices to authenticated;
grant select, insert, update, delete on public.daily_totals to authenticated;
grant select, insert, update, delete on public.presence to authenticated;
grant select, insert, update, delete on public.friendships to authenticated;
grant select on public.presence_public to authenticated;

revoke execute on function public.find_user_id(text) from public;
revoke execute on function public.can_see(uuid) from public;
revoke execute on function public.are_friends(uuid, uuid) from public;
grant execute on function public.find_user_id(text) to authenticated;
grant execute on function public.can_see(uuid) to authenticated;
grant execute on function public.are_friends(uuid, uuid) to authenticated;
