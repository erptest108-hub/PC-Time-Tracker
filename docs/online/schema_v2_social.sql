-- PC Time Tracker: schema v2 (social profiles, notes, privacy lockdown, RPCs)
-- Idempotent: safe to run on top of schema v1 (with or without earlier v2 draft).

-- ------------------------------------------------------------ 1. profiles upgrades
alter table public.profiles
  add column if not exists bio text not null default '' check (char_length(bio) <= 240),
  add column if not exists custom_status text not null default '' check (char_length(custom_status) <= 100),
  add column if not exists status_emoji text not null default '' check (char_length(status_emoji) <= 16),
  add column if not exists status_expires_at timestamptz,
  add column if not exists accent_color text not null default '#7c5cff',
  add column if not exists invisible_mode boolean not null default false,
  add column if not exists share_status_note boolean not null default false,
  add column if not exists share_streak boolean not null default false,
  add column if not exists updated_at timestamptz not null default now();

do $$
begin
  if not exists (
    select 1 from pg_constraint where conname = 'profiles_accent_color_hex'
  ) then
    alter table public.profiles
      add constraint profiles_accent_color_hex check (accent_color ~ '^#[0-9a-fA-F]{6}$');
  end if;
end $$;

create or replace function public.touch_updated_at()
returns trigger
language plpgsql
set search_path = ''
as $$
begin
  new.updated_at := now();
  return new;
end;
$$;

drop trigger if exists profiles_touch on public.profiles;
create trigger profiles_touch
  before update on public.profiles
  for each row execute function public.touch_updated_at();

-- ------------------------------------------------------------ 2. bridge local device_id -> uuid
alter table public.devices
  add column if not exists client_key text;

create unique index if not exists devices_user_client_key_idx
  on public.devices (user_id, client_key);

-- ------------------------------------------------------------ 3. private friend notes & pins (Discord-style)
create table if not exists public.friend_notes (
  owner_id uuid not null references auth.users (id) on delete cascade,
  target_id uuid not null references auth.users (id) on delete cascade,
  note text not null default '' check (char_length(note) <= 500),
  pinned boolean not null default false,
  updated_at timestamptz not null default now(),
  primary key (owner_id, target_id),
  check (owner_id <> target_id)
);

drop trigger if exists friend_notes_touch on public.friend_notes;
create trigger friend_notes_touch
  before insert or update on public.friend_notes
  for each row execute function public.touch_updated_at();

alter table public.friend_notes enable row level security;
drop policy if exists friend_notes_own on public.friend_notes;
create policy friend_notes_own on public.friend_notes
  for all using (owner_id = auth.uid()) with check (owner_id = auth.uid());

-- ------------------------------------------------------------ 4. personal synced notes (account-linked)
create table if not exists public.user_notes (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references auth.users (id) on delete cascade,
  day date not null default current_date,
  title text not null default '' check (char_length(title) <= 120),
  body text not null default '' check (char_length(body) <= 4000),
  app_name text check (app_name is null or char_length(app_name) <= 120),
  pinned boolean not null default false,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index if not exists user_notes_user_day_idx on public.user_notes (user_id, day desc);

drop trigger if exists user_notes_touch on public.user_notes;
create trigger user_notes_touch
  before insert or update on public.user_notes
  for each row execute function public.touch_updated_at();

alter table public.user_notes enable row level security;
drop policy if exists user_notes_own on public.user_notes;
create policy user_notes_own on public.user_notes
  for all using (user_id = auth.uid()) with check (user_id = auth.uid());

-- ------------------------------------------------------------ 5. least-privilege grants
grant usage on schema public to authenticated;

revoke all on
  public.profiles,
  public.devices,
  public.daily_totals,
  public.presence,
  public.friendships,
  public.presence_public,
  public.friend_notes,
  public.user_notes
from anon;

revoke truncate, references, trigger on
  public.profiles,
  public.devices,
  public.daily_totals,
  public.presence,
  public.friendships,
  public.presence_public,
  public.friend_notes,
  public.user_notes
from authenticated;

revoke update on public.profiles from authenticated;
grant select on public.profiles to authenticated;
grant update (
  username,
  display_name,
  bio,
  custom_status,
  status_emoji,
  status_expires_at,
  accent_color,
  profile_visibility,
  share_totals,
  share_presence,
  share_program_names,
  share_status_note,
  share_streak,
  invisible_mode
) on public.profiles to authenticated;

grant select, insert, update, delete on
  public.devices,
  public.daily_totals,
  public.presence,
  public.friendships,
  public.friend_notes,
  public.user_notes
to authenticated;
grant select on public.presence_public to authenticated;

-- ------------------------------------------------------------ 6. privacy & block helpers
create or replace function public.is_blocked(a uuid, b uuid)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select exists (
    select 1
    from public.friendships f
    where f.status = 'blocked'
      and ((f.requester_id = a and f.addressee_id = b)
        or (f.requester_id = b and f.addressee_id = a))
  );
$$;
revoke execute on function public.is_blocked(uuid, uuid) from public, anon, authenticated;

create or replace function public.are_friends(a uuid, b uuid)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select exists (
    select 1
    from public.friendships f
    where f.status = 'accepted'
      and ((f.requester_id = a and f.addressee_id = b)
        or (f.requester_id = b and f.addressee_id = a))
  );
$$;
revoke execute on function public.are_friends(uuid, uuid) from public, anon, authenticated;

create or replace function public.can_see(owner uuid)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select auth.uid() = owner
    or (
      not public.is_blocked(auth.uid(), owner)
      and exists (
        select 1
        from public.profiles p
        where p.id = owner
          and (
            p.profile_visibility = 'public'
            or (p.profile_visibility = 'friends' and public.are_friends(auth.uid(), owner))
          )
      )
    );
$$;
revoke execute on function public.can_see(uuid) from public, anon;
grant execute on function public.can_see(uuid) to authenticated;

create or replace function public.find_user_id(p_username text)
returns uuid
language sql
stable
security definer
set search_path = ''
as $$
  select p.id
  from public.profiles p
  where p.username = lower(trim(p_username))
    and not public.is_blocked(auth.uid(), p.id);
$$;
revoke execute on function public.find_user_id(text) from public, anon;
grant execute on function public.find_user_id(text) to authenticated;

-- Close raw presence privacy bypass (friends read only via get_online_directory)
drop policy if exists presence_select on public.presence;
create policy presence_select on public.presence
  for select using (user_id = auth.uid());

-- Tighten friendships RLS
drop policy if exists friendships_request on public.friendships;
create policy friendships_request on public.friendships
  for insert with check (
    requester_id = auth.uid()
    and status = 'pending'
    and not public.is_blocked(requester_id, addressee_id)
  );

drop policy if exists friendships_accept on public.friendships;
create policy friendships_accept on public.friendships
  for update
  using (addressee_id = auth.uid() and status = 'pending')
  with check (addressee_id = auth.uid() and status = 'accepted');

-- ------------------------------------------------------------ 7. device + sync RPCs
create or replace function public.register_device(p_client_key text, p_name text)
returns uuid
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_uid uuid := auth.uid();
  v_key text := left(nullif(trim(p_client_key), ''), 80);
  v_name text := left(coalesce(nullif(trim(p_name), ''), 'My PC'), 60);
  v_id uuid;
begin
  if v_uid is null then
    raise exception 'Not authenticated';
  end if;
  if v_key is null then
    raise exception 'Device key is required';
  end if;

  insert into public.devices (user_id, client_key, name, last_seen_at)
  values (v_uid, v_key, v_name, now())
  on conflict (user_id, client_key) do update
    set name = excluded.name,
        last_seen_at = now()
  returning id into v_id;

  return v_id;
end;
$$;
revoke execute on function public.register_device(text, text) from public, anon;
grant execute on function public.register_device(text, text) to authenticated;

create or replace function public.upsert_presence(
  p_client_key text,
  p_device_name text,
  p_state text,
  p_program_name text default null,
  p_category text default null,
  p_started_at timestamptz default null
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_uid uuid := auth.uid();
  v_dev uuid;
  v_prog text;
  v_cat text;
  v_start timestamptz;
begin
  if v_uid is null then
    raise exception 'Not authenticated';
  end if;
  if p_state not in ('playing', 'using', 'idle', 'offline') then
    raise exception 'Invalid presence state';
  end if;

  v_dev := public.register_device(p_client_key, p_device_name);

  if p_state in ('playing', 'using') then
    v_prog := left(nullif(trim(coalesce(p_program_name, '')), ''), 120);
    v_cat := case when p_category in ('game', 'app') then p_category else null end;
    v_start := least(coalesce(p_started_at, now()), now());
  else
    v_prog := null;
    v_cat := null;
    v_start := null;
  end if;

  insert into public.presence (user_id, device_id, state, program_name, category, started_at, updated_at)
  values (v_uid, v_dev, p_state, v_prog, v_cat, v_start, now())
  on conflict (user_id) do update
    set device_id = excluded.device_id,
        state = excluded.state,
        program_name = excluded.program_name,
        category = excluded.category,
        started_at = excluded.started_at,
        updated_at = now();
end;
$$;
revoke execute on function public.upsert_presence(text, text, text, text, text, timestamptz) from public, anon;
grant execute on function public.upsert_presence(text, text, text, text, text, timestamptz) to authenticated;

create or replace function public.upsert_daily_total(
  p_client_key text,
  p_device_name text,
  p_day date,
  p_games_seconds integer,
  p_apps_seconds integer
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_uid uuid := auth.uid();
  v_dev uuid;
  v_games integer := least(greatest(coalesce(p_games_seconds, 0), 0), 86400);
  v_apps integer := least(greatest(coalesce(p_apps_seconds, 0), 0), 86400 - v_games);
begin
  if v_uid is null then
    raise exception 'Not authenticated';
  end if;
  if p_day is null or p_day > current_date + 1 or p_day < current_date - 400 then
    raise exception 'Day out of allowed sync range';
  end if;

  v_dev := public.register_device(p_client_key, p_device_name);

  insert into public.daily_totals (user_id, device_id, day, games_seconds, apps_seconds, updated_at)
  values (v_uid, v_dev, p_day, v_games, v_apps, now())
  on conflict (user_id, device_id, day) do update
    set games_seconds = excluded.games_seconds,
        apps_seconds = excluded.apps_seconds,
        updated_at = now();
end;
$$;
revoke execute on function public.upsert_daily_total(text, text, date, integer, integer) from public, anon;
grant execute on function public.upsert_daily_total(text, text, date, integer, integer) to authenticated;

-- ------------------------------------------------------------ 8. profile, friends, block & directory RPCs
create or replace function public.get_my_profile()
returns table (
  user_id uuid,
  username text,
  display_name text,
  bio text,
  custom_status text,
  status_emoji text,
  status_expires_at timestamptz,
  accent_color text,
  profile_visibility text,
  share_totals boolean,
  share_presence boolean,
  share_program_names boolean,
  share_status_note boolean,
  share_streak boolean,
  invisible_mode boolean
)
language sql
stable
security definer
set search_path = ''
as $$
  select
    p.id,
    p.username,
    p.display_name,
    p.bio,
    p.custom_status,
    p.status_emoji,
    p.status_expires_at,
    p.accent_color,
    p.profile_visibility,
    p.share_totals,
    p.share_presence,
    p.share_program_names,
    p.share_status_note,
    p.share_streak,
    p.invisible_mode
  from public.profiles p
  where p.id = auth.uid();
$$;
revoke execute on function public.get_my_profile() from public, anon;
grant execute on function public.get_my_profile() to authenticated;

create or replace function public.send_friend_request(p_username text)
returns text
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_uid uuid := auth.uid();
  v_target uuid;
  v_existing record;
begin
  if v_uid is null then
    raise exception 'Not authenticated';
  end if;

  select p.id into v_target
  from public.profiles p
  where p.username = lower(trim(p_username));

  if v_target is null or public.is_blocked(v_uid, v_target) then
    return 'not_found';
  end if;
  if v_target = v_uid then
    return 'self';
  end if;

  select * into v_existing
  from public.friendships f
  where (f.requester_id = v_uid and f.addressee_id = v_target)
     or (f.requester_id = v_target and f.addressee_id = v_uid)
  limit 1;

  if found then
    if v_existing.status = 'accepted' then
      return 'already_friends';
    elsif v_existing.status = 'pending' and v_existing.requester_id = v_target then
      update public.friendships
      set status = 'accepted'
      where requester_id = v_target and addressee_id = v_uid;
      return 'accepted';
    elsif v_existing.status = 'pending' then
      return 'already_pending';
    else
      return 'not_found';
    end if;
  end if;

  insert into public.friendships (requester_id, addressee_id, status)
  values (v_uid, v_target, 'pending');
  return 'sent';
end;
$$;
revoke execute on function public.send_friend_request(text) from public, anon;
grant execute on function public.send_friend_request(text) to authenticated;

create or replace function public.block_user(p_target uuid)
returns void
language plpgsql
security definer
set search_path = ''
as $$
begin
  if auth.uid() is null then
    raise exception 'Not authenticated';
  end if;
  if p_target = auth.uid() then
    raise exception 'Cannot block yourself';
  end if;

  delete from public.friendships
  where (requester_id = auth.uid() and addressee_id = p_target)
     or (requester_id = p_target and addressee_id = auth.uid());

  insert into public.friendships (requester_id, addressee_id, status)
  values (auth.uid(), p_target, 'blocked');
end;
$$;
revoke execute on function public.block_user(uuid) from public, anon;
grant execute on function public.block_user(uuid) to authenticated;

create or replace function public.unblock_user(p_target uuid)
returns void
language sql
security definer
set search_path = ''
as $$
  delete from public.friendships
  where requester_id = auth.uid()
    and addressee_id = p_target
    and status = 'blocked';
$$;
revoke execute on function public.unblock_user(uuid) from public, anon;
grant execute on function public.unblock_user(uuid) to authenticated;

drop function if exists public.get_blocked_users();
create or replace function public.get_blocked_users()
returns table (
  user_id uuid,
  username text,
  display_name text,
  blocked_at timestamptz
)
language sql
stable
security definer
set search_path = ''
as $$
  select p.id, p.username, p.display_name, f.created_at
  from public.friendships f
  join public.profiles p on p.id = f.addressee_id
  where f.requester_id = auth.uid()
    and f.status = 'blocked'
  order by f.created_at desc;
$$;
revoke execute on function public.get_blocked_users() from public, anon;
grant execute on function public.get_blocked_users() to authenticated;

drop function if exists public.get_online_directory(text, date);
create or replace function public.get_online_directory(
  p_scope text default 'friends',
  p_today date default current_date
)
returns table (
  user_id uuid,
  username text,
  display_name text,
  bio text,
  accent_color text,
  profile_visibility text,
  relation text,
  effective_state text,
  program_name text,
  category text,
  started_at timestamptz,
  updated_at timestamptz,
  custom_status text,
  status_emoji text,
  today_games_seconds integer,
  today_apps_seconds integer,
  streak_days integer,
  is_pinned boolean,
  my_note text
)
language sql
stable
security definer
set search_path = ''
as $$
  with me as (
    select auth.uid() as uid
  ),
  candidates as (
    select
      p.id,
      p.username,
      p.display_name,
      p.bio,
      p.custom_status,
      p.status_emoji,
      p.status_expires_at,
      p.accent_color,
      p.profile_visibility,
      p.share_totals,
      p.share_presence,
      p.share_program_names,
      p.share_status_note,
      p.share_streak,
      p.invisible_mode,
      (p.id = m.uid) as is_self,
      case
        when p.id = m.uid then 'self'
        when public.are_friends(m.uid, p.id) then 'friend'
        else 'public'
      end as rel,
      public.can_see(p.id) as allowed
    from public.profiles p
    cross join me m
    where not public.is_blocked(m.uid, p.id)
      and (
        (p_scope = 'public' and p.profile_visibility = 'public')
        or (p_scope <> 'public' and (p.id = m.uid or public.are_friends(m.uid, p.id)))
      )
  )
  select
    c.id as user_id,
    c.username,
    c.display_name,
    case when c.is_self or c.allowed then c.bio else '' end as bio,
    c.accent_color,
    c.profile_visibility,
    c.rel as relation,
    case
      when not (c.is_self or (c.allowed and c.share_presence and not c.invisible_mode)) then 'offline'
      when pr.user_id is null then 'offline'
      when pr.updated_at < now() - interval '2 minutes' then 'offline'
      else pr.state
    end as effective_state,
    case
      when (
        c.is_self
        or (c.allowed and c.share_presence and not c.invisible_mode and c.share_program_names)
      )
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state in ('playing', 'using')
      then pr.program_name
      else null
    end as program_name,
    case
      when (
        c.is_self
        or (c.allowed and c.share_presence and not c.invisible_mode and c.share_program_names)
      )
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state in ('playing', 'using')
      then pr.category
      else null
    end as category,
    case
      when (c.is_self or (c.allowed and c.share_presence and not c.invisible_mode))
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state in ('playing', 'using')
      then pr.started_at
      else null
    end as started_at,
    case
      when c.is_self or (c.allowed and c.share_presence and not c.invisible_mode)
      then pr.updated_at
      else null
    end as updated_at,
    case
      when (c.is_self or (c.allowed and c.share_status_note and not c.invisible_mode))
        and (c.status_expires_at is null or c.status_expires_at > now())
      then c.custom_status
      else ''
    end as custom_status,
    case
      when (c.is_self or (c.allowed and c.share_status_note and not c.invisible_mode))
        and (c.status_expires_at is null or c.status_expires_at > now())
      then c.status_emoji
      else ''
    end as status_emoji,
    case
      when c.is_self or (c.allowed and c.share_totals) then (
        select coalesce(sum(dt.games_seconds), 0)::integer
        from public.daily_totals dt
        where dt.user_id = c.id and dt.day = p_today
      )
      else null
    end as today_games_seconds,
    case
      when c.is_self or (c.allowed and c.share_totals) then (
        select coalesce(sum(dt.apps_seconds), 0)::integer
        from public.daily_totals dt
        where dt.user_id = c.id and dt.day = p_today
      )
      else null
    end as today_apps_seconds,
    case
      when c.is_self or (c.allowed and c.share_streak) then (
        with active_days as (
          select dt.day
          from public.daily_totals dt
          where dt.user_id = c.id
            and dt.day between p_today - 90 and p_today
          group by dt.day
          having sum(dt.games_seconds + dt.apps_seconds) > 0
        ),
        anchor as (
          select case
            when exists (select 1 from active_days where day = p_today) then p_today
            else p_today - 1
          end as start_day
        ),
        numbered as (
          select a.day, (anc.start_day - a.day) as diff,
                 row_number() over (order by a.day desc) - 1 as rn
          from active_days a
          cross join anchor anc
          where a.day <= anc.start_day
        )
        select count(*)::integer from numbered where diff = rn
      )
      else null
    end as streak_days,
    coalesce(fn.pinned, false) as is_pinned,
    coalesce(fn.note, '') as my_note
  from candidates c
  cross join me m
  left join public.presence pr on pr.user_id = c.id
  left join public.friend_notes fn on fn.owner_id = m.uid and fn.target_id = c.id
  order by
    coalesce(fn.pinned, false) desc,
    case when c.is_self then 0 else 1 end,
    case
      when (c.is_self or (c.allowed and c.share_presence and not c.invisible_mode))
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state = 'playing' then 0
      when (c.is_self or (c.allowed and c.share_presence and not c.invisible_mode))
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state = 'using' then 1
      when (c.is_self or (c.allowed and c.share_presence and not c.invisible_mode))
        and pr.updated_at >= now() - interval '2 minutes'
        and pr.state = 'idle' then 2
      else 3
    end,
    c.username;
$$;
revoke execute on function public.get_online_directory(text, date) from public, anon;
grant execute on function public.get_online_directory(text, date) to authenticated;

drop function if exists public.get_user_screen_time(uuid, date, date);
create or replace function public.get_user_screen_time(
  p_target uuid,
  p_start_day date,
  p_end_day date
)
returns table (
  day date,
  games_seconds integer,
  apps_seconds integer
)
language sql
stable
security definer
set search_path = ''
as $$
  select
    dt.day,
    coalesce(sum(dt.games_seconds), 0)::integer as games_seconds,
    coalesce(sum(dt.apps_seconds), 0)::integer as apps_seconds
  from public.daily_totals dt
  join public.profiles p on p.id = dt.user_id
  where dt.user_id = p_target
    and dt.day between p_start_day and p_end_day
    and (p_end_day - p_start_day) <= 90
    and public.can_see(p_target)
    and (p_target = auth.uid() or p.share_totals)
  group by dt.day
  order by dt.day desc;
$$;
revoke execute on function public.get_user_screen_time(uuid, date, date) from public, anon;
grant execute on function public.get_user_screen_time(uuid, date, date) to authenticated;

drop function if exists public.get_pending_requests();
create or replace function public.get_pending_requests()
returns table (
  other_user_id uuid,
  username text,
  display_name text,
  direction text,
  created_at timestamptz
)
language sql
stable
security definer
set search_path = ''
as $$
  select
    case when f.addressee_id = auth.uid() then f.requester_id else f.addressee_id end as other_user_id,
    p.username,
    p.display_name,
    case when f.addressee_id = auth.uid() then 'incoming' else 'outgoing' end as direction,
    f.created_at
  from public.friendships f
  join public.profiles p
    on p.id = case when f.addressee_id = auth.uid() then f.requester_id else f.addressee_id end
  where f.status = 'pending'
    and (f.requester_id = auth.uid() or f.addressee_id = auth.uid())
    and not public.is_blocked(f.requester_id, f.addressee_id)
  order by f.created_at desc;
$$;
revoke execute on function public.get_pending_requests() from public, anon;
grant execute on function public.get_pending_requests() to authenticated;

-- Removes all synced cloud data & resets profile to private (auth user deletion stays admin/Edge Function)
create or replace function public.clear_my_online_data()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  v_uid uuid := auth.uid();
begin
  if v_uid is null then
    raise exception 'Not authenticated';
  end if;
  delete from public.daily_totals where user_id = v_uid;
  delete from public.presence where user_id = v_uid;
  delete from public.devices where user_id = v_uid;
  delete from public.friend_notes where owner_id = v_uid or target_id = v_uid;
  delete from public.user_notes where user_id = v_uid;
  delete from public.friendships where requester_id = v_uid or addressee_id = v_uid;
  update public.profiles
  set profile_visibility = 'private',
      share_totals = false,
      share_presence = false,
      share_program_names = false,
      share_status_note = false,
      share_streak = false,
      custom_status = '',
      status_emoji = '',
      bio = '',
      invisible_mode = false
  where id = v_uid;
end;
$$;
revoke execute on function public.clear_my_online_data() from public, anon;
grant execute on function public.clear_my_online_data() to authenticated;