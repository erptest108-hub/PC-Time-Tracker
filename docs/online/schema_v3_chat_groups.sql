-- =====================================================================
-- PC Time Tracker v2.0.0 — Schema v3: Direct Messages & Group Chats
-- Safe to re-run (idempotent). Requires Schema v2.
-- =====================================================================

create extension if not exists pgcrypto;

-- 1) Tables ------------------------------------------------------------
create table if not exists public.conversations (
    id uuid primary key default gen_random_uuid(),
    kind text not null check (kind in ('dm', 'group')),
    title text not null default '' check (char_length(title) <= 60),
    accent_color text not null default '#7c5cff' check (accent_color ~ '^#[0-9A-Fa-f]{6}$'),
    dm_key text unique,
    created_by uuid references auth.users(id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    last_message_at timestamptz,
    last_message_preview text not null default '' check (char_length(last_message_preview) <= 140)
);

create table if not exists public.conversation_members (
    conversation_id uuid not null references public.conversations(id) on delete cascade,
    user_id uuid not null references auth.users(id) on delete cascade,
    role text not null default 'member' check (role in ('owner', 'member')),
    joined_at timestamptz not null default now(),
    last_read_at timestamptz not null default now(),
    primary key (conversation_id, user_id)
);
create index if not exists idx_conv_members_user on public.conversation_members (user_id, conversation_id);

create table if not exists public.messages (
    id uuid primary key default gen_random_uuid(),
    conversation_id uuid not null references public.conversations(id) on delete cascade,
    sender_id uuid references auth.users(id) on delete set null,
    msg_type text not null default 'text' check (msg_type in ('text', 'stats', 'system')),
    body text not null default '' check (char_length(body) <= 2000),
    meta jsonb not null default '{}'::jsonb,
    reply_to_id uuid references public.messages(id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    edited_at timestamptz,
    deleted_at timestamptz
);
create index if not exists idx_messages_conv_created on public.messages (conversation_id, created_at desc);

create table if not exists public.message_reactions (
    message_id uuid not null references public.messages(id) on delete cascade,
    user_id uuid not null references auth.users(id) on delete cascade,
    emoji text not null check (char_length(emoji) between 1 and 8),
    created_at timestamptz not null default now(),
    primary key (message_id, user_id, emoji)
);
create index if not exists idx_reactions_msg on public.message_reactions (message_id);

drop trigger if exists trg_conversations_updated on public.conversations;
create trigger trg_conversations_updated
    before update on public.conversations
    for each row execute function public.touch_updated_at();

drop trigger if exists trg_messages_updated on public.messages;
create trigger trg_messages_updated
    before update on public.messages
    for each row execute function public.touch_updated_at();

-- 2) Non-recursive RLS helpers -----------------------------------------
create or replace function public.is_chat_member(p_conv uuid, p_user uuid)
returns boolean
language sql
stable
security definer
set search_path = public
as $$
    select exists (
        select 1 from public.conversation_members cm
        where cm.conversation_id = p_conv and cm.user_id = p_user
    );
$$;

create or replace function public.is_chat_owner(p_conv uuid, p_user uuid)
returns boolean
language sql
stable
security definer
set search_path = public
as $$
    select exists (
        select 1 from public.conversation_members cm
        where cm.conversation_id = p_conv and cm.user_id = p_user and cm.role = 'owner'
    );
$$;

create or replace function public.dm_other_user(p_conv uuid, p_me uuid)
returns uuid
language sql
stable
security definer
set search_path = public
as $$
    select cm.user_id
    from public.conversation_members cm
    where cm.conversation_id = p_conv and cm.user_id <> p_me
    limit 1;
$$;

-- 3) Row Level Security (read own memberships; all writes via RPCs) ----
alter table public.conversations enable row level security;
alter table public.conversation_members enable row level security;
alter table public.messages enable row level security;
alter table public.message_reactions enable row level security;

drop policy if exists conversations_select on public.conversations;
create policy conversations_select on public.conversations
    for select to authenticated
    using (public.is_chat_member(id, auth.uid()));

drop policy if exists conv_members_select on public.conversation_members;
create policy conv_members_select on public.conversation_members
    for select to authenticated
    using (public.is_chat_member(conversation_id, auth.uid()));

drop policy if exists messages_select on public.messages;
create policy messages_select on public.messages
    for select to authenticated
    using (public.is_chat_member(conversation_id, auth.uid()));

drop policy if exists reactions_select on public.message_reactions;
create policy reactions_select on public.message_reactions
    for select to authenticated
    using (
        exists (
            select 1 from public.messages m
            where m.id = message_id and public.is_chat_member(m.conversation_id, auth.uid())
        )
    );

revoke insert, update, delete on public.conversations from anon, authenticated;
revoke insert, update, delete on public.conversation_members from anon, authenticated;
revoke insert, update, delete on public.messages from anon, authenticated;
revoke insert, update, delete on public.message_reactions from anon, authenticated;

-- 4) Conversation & Group RPCs -----------------------------------------
create or replace function public.get_or_create_dm(p_target uuid)
returns uuid
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_key text;
    v_conv uuid;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if p_target is null or p_target = v_me then raise exception 'Invalid recipient'; end if;
    if public.is_blocked(v_me, p_target) then raise exception 'Cannot message a blocked user'; end if;
    if not public.are_friends(v_me, p_target) then raise exception 'You can only DM accepted friends'; end if;

    v_key := least(v_me::text, p_target::text) || ':' || greatest(v_me::text, p_target::text);

    select c.id into v_conv from public.conversations c where c.dm_key = v_key;
    if v_conv is null then
        insert into public.conversations (kind, title, dm_key, created_by, last_message_at, last_message_preview)
        values ('dm', '', v_key, v_me, now(), '')
        on conflict (dm_key) do nothing
        returning id into v_conv;

        if v_conv is null then
            select c.id into v_conv from public.conversations c where c.dm_key = v_key;
        end if;
    end if;

    insert into public.conversation_members (conversation_id, user_id, role)
    values (v_conv, v_me, 'member'), (v_conv, p_target, 'member')
    on conflict do nothing;

    return v_conv;
end;
$$;

create or replace function public.create_group_chat(
    p_title text,
    p_accent text default '#7c5cff',
    p_members uuid[] default '{}'
)
returns uuid
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_title text := btrim(coalesce(p_title, ''));
    v_accent text := coalesce(nullif(btrim(p_accent), ''), '#7c5cff');
    v_conv uuid;
    v_uid uuid;
    v_added int := 0;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if char_length(v_title) < 1 or char_length(v_title) > 60 then
        raise exception 'Group name must be 1-60 characters';
    end if;
    if v_accent !~ '^#[0-9A-Fa-f]{6}$' then v_accent := '#7c5cff'; end if;

    insert into public.conversations (kind, title, accent_color, created_by, last_message_at, last_message_preview)
    values ('group', v_title, v_accent, v_me, now(), 'Group created')
    returning id into v_conv;

    insert into public.conversation_members (conversation_id, user_id, role)
    values (v_conv, v_me, 'owner');

    foreach v_uid in array coalesce(p_members, '{}'::uuid[]) loop
        exit when v_added >= 49;
        if v_uid is not null and v_uid <> v_me
           and public.are_friends(v_me, v_uid)
           and not public.is_blocked(v_me, v_uid) then
            insert into public.conversation_members (conversation_id, user_id, role)
            values (v_conv, v_uid, 'member')
            on conflict do nothing;
            if found then v_added := v_added + 1; end if;
        end if;
    end loop;

    insert into public.messages (conversation_id, sender_id, msg_type, body)
    values (v_conv, v_me, 'system', 'created the group "' || v_title || '".');

    return v_conv;
end;
$$;

create or replace function public.add_group_member(p_conv uuid, p_target uuid)
returns text
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_kind text;
    v_cnt int;
    v_uname text;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if not public.is_chat_member(p_conv, v_me) then raise exception 'Not a member of this group'; end if;
    select c.kind into v_kind from public.conversations c where c.id = p_conv;
    if v_kind <> 'group' then raise exception 'Only groups accept new members'; end if;
    if p_target is null or p_target = v_me then return 'invalid'; end if;
    if public.is_blocked(v_me, p_target) then raise exception 'Cannot invite a blocked user'; end if;
    if not public.are_friends(v_me, p_target) then raise exception 'You can only invite accepted friends'; end if;

    select count(*) into v_cnt from public.conversation_members cm where cm.conversation_id = p_conv;
    if v_cnt >= 50 then raise exception 'Group is full (50 members max)'; end if;

    insert into public.conversation_members (conversation_id, user_id, role)
    values (p_conv, p_target, 'member')
    on conflict do nothing;
    if not found then return 'already_member'; end if;

    select p.username into v_uname from public.profiles p where p.id = p_target;
    insert into public.messages (conversation_id, sender_id, msg_type, body)
    values (p_conv, v_me, 'system', 'added @' || coalesce(v_uname, 'user') || ' to the group.');

    update public.conversations
    set last_message_at = now(), last_message_preview = 'Member joined'
    where id = p_conv;

    return 'added';
end;
$$;

create or replace function public.rename_group_chat(
    p_conv uuid,
    p_title text,
    p_accent text default null
)
returns void
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_title text := btrim(coalesce(p_title, ''));
    v_kind text;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if not public.is_chat_owner(p_conv, v_me) then raise exception 'Only the group owner can rename it'; end if;
    select c.kind into v_kind from public.conversations c where c.id = p_conv;
    if v_kind <> 'group' then raise exception 'Not a group chat'; end if;
    if char_length(v_title) < 1 or char_length(v_title) > 60 then
        raise exception 'Group name must be 1-60 characters';
    end if;

    update public.conversations
    set title = v_title,
        accent_color = case when p_accent is not null and p_accent ~ '^#[0-9A-Fa-f]{6}$' then p_accent else accent_color end
    where id = p_conv;

    insert into public.messages (conversation_id, sender_id, msg_type, body)
    values (p_conv, v_me, 'system', 'renamed the group to "' || v_title || '".');
end;
$$;

create or replace function public.leave_group_chat(p_conv uuid)
returns void
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_kind text;
    v_role text;
    v_next uuid;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    select c.kind into v_kind from public.conversations c where c.id = p_conv;
    if v_kind <> 'group' then raise exception 'Only groups can be left'; end if;

    select cm.role into v_role
    from public.conversation_members cm
    where cm.conversation_id = p_conv and cm.user_id = v_me;
    if v_role is null then return; end if;

    delete from public.conversation_members cm where cm.conversation_id = p_conv and cm.user_id = v_me;

    select cm.user_id into v_next
    from public.conversation_members cm
    where cm.conversation_id = p_conv
    order by cm.joined_at asc
    limit 1;

    if v_next is null then
        delete from public.conversations where id = p_conv;
        return;
    end if;

    if v_role = 'owner' then
        update public.conversation_members set role = 'owner'
        where conversation_id = p_conv and user_id = v_next;
    end if;

    insert into public.messages (conversation_id, sender_id, msg_type, body)
    values (p_conv, v_me, 'system', 'left the group.');
end;
$$;

create or replace function public.list_my_conversations()
returns table (
    conversation_id uuid,
    kind text,
    title text,
    accent_color text,
    other_user_id uuid,
    other_username text,
    other_display_name text,
    my_role text,
    member_count int,
    last_message_at timestamptz,
    last_message_preview text,
    unread_count bigint,
    is_blocked_dm boolean
)
language sql
stable
security definer
set search_path = public
as $$
    select
        c.id as conversation_id,
        c.kind,
        c.title,
        case when c.kind = 'dm' then coalesce(op.accent_color, '#7c5cff') else c.accent_color end as accent_color,
        case when c.kind = 'dm' then op.id else null end as other_user_id,
        case when c.kind = 'dm' then op.username else null end as other_username,
        case when c.kind = 'dm' then op.display_name else null end as other_display_name,
        me.role as my_role,
        (select count(*)::int from public.conversation_members mc where mc.conversation_id = c.id) as member_count,
        coalesce(c.last_message_at, c.created_at) as last_message_at,
        c.last_message_preview,
        (
            select count(*)::bigint
            from public.messages msg
            where msg.conversation_id = c.id
              and msg.created_at > me.last_read_at
              and msg.sender_id is distinct from auth.uid()
              and msg.deleted_at is null
              and msg.msg_type <> 'system'
        ) as unread_count,
        case
            when c.kind = 'dm' and op.id is not null then public.is_blocked(auth.uid(), op.id)
            else false
        end as is_blocked_dm
    from public.conversation_members me
    join public.conversations c on c.id = me.conversation_id
    left join lateral (
        select p.id, p.username, p.display_name, p.accent_color
        from public.conversation_members ocm
        join public.profiles p on p.id = ocm.user_id
        where c.kind = 'dm' and ocm.conversation_id = c.id and ocm.user_id <> auth.uid()
        limit 1
    ) op on true
    where me.user_id = auth.uid()
    order by coalesce(c.last_message_at, c.created_at) desc;
$$;

create or replace function public.get_conversation_members(p_conv uuid)
returns table (
    user_id uuid,
    username text,
    display_name text,
    accent_color text,
    role text,
    joined_at timestamptz
)
language sql
stable
security definer
set search_path = public
as $$
    select
        p.id as user_id,
        coalesce(p.username, 'user') as username,
        coalesce(p.display_name, '') as display_name,
        coalesce(p.accent_color, '#7c5cff') as accent_color,
        cm.role,
        cm.joined_at
    from public.conversation_members cm
    left join public.profiles p on p.id = cm.user_id
    where cm.conversation_id = p_conv
      and public.is_chat_member(p_conv, auth.uid())
    order by case when cm.role = 'owner' then 0 else 1 end, cm.joined_at asc;
$$;

-- 5) Messaging & Reactions RPCs ----------------------------------------
create or replace function public.get_chat_messages(
    p_conv uuid,
    p_limit int default 80,
    p_before timestamptz default null
)
returns table (
    id uuid,
    sender_id uuid,
    sender_username text,
    sender_display_name text,
    sender_accent text,
    msg_type text,
    body text,
    meta jsonb,
    reply_to_id uuid,
    reply_preview text,
    created_at timestamptz,
    edited_at timestamptz,
    deleted_at timestamptz,
    reactions jsonb
)
language sql
stable
security definer
set search_path = public
as $$
    with limited as (
        select m.*
        from public.messages m
        where m.conversation_id = p_conv
          and public.is_chat_member(p_conv, auth.uid())
          and (p_before is null or m.created_at < p_before)
        order by m.created_at desc
        limit least(greatest(coalesce(p_limit, 80), 1), 200)
    )
    select
        m.id,
        m.sender_id,
        coalesce(sp.username, 'deleted') as sender_username,
        coalesce(sp.display_name, '') as sender_display_name,
        coalesce(sp.accent_color, '#7c5cff') as sender_accent,
        m.msg_type,
        case when m.deleted_at is not null then '' else m.body end as body,
        case when m.deleted_at is not null then '{}'::jsonb else m.meta end as meta,
        m.reply_to_id,
        case
            when m.reply_to_id is null then ''
            when rm.id is null or rm.deleted_at is not null then '[deleted message]'
            when rm.msg_type = 'stats' then '@' || coalesce(rp.username, 'user') || ': Shared screen-time card'
            else '@' || coalesce(rp.username, 'user') || ': ' || left(rm.body, 70)
        end as reply_preview,
        m.created_at,
        m.edited_at,
        m.deleted_at,
        coalesce((
            select jsonb_agg(
                jsonb_build_object(
                    'emoji', g.emoji,
                    'count', g.cnt,
                    'mine', g.mine
                ) order by g.cnt desc, g.emoji asc
            )
            from (
                select
                    r.emoji,
                    count(*)::int as cnt,
                    bool_or(r.user_id = auth.uid()) as mine
                from public.message_reactions r
                where r.message_id = m.id
                group by r.emoji
            ) g
        ), '[]'::jsonb) as reactions
    from limited m
    left join public.profiles sp on sp.id = m.sender_id
    left join public.messages rm on rm.id = m.reply_to_id
    left join public.profiles rp on rp.id = rm.sender_id
    order by m.created_at asc;
$$;

create or replace function public.send_chat_message(
    p_conv uuid,
    p_body text,
    p_msg_type text default 'text',
    p_meta jsonb default '{}'::jsonb,
    p_reply_to uuid default null
)
returns uuid
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_kind text;
    v_other uuid;
    v_body text := btrim(coalesce(p_body, ''));
    v_meta jsonb := coalesce(p_meta, '{}'::jsonb);
    v_msg_id uuid;
    v_preview text;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if not public.is_chat_member(p_conv, v_me) then raise exception 'Not a member of this conversation'; end if;
    if p_msg_type not in ('text', 'stats') then raise exception 'Invalid message type'; end if;

    select c.kind into v_kind from public.conversations c where c.id = p_conv;
    if v_kind = 'dm' then
        v_other := public.dm_other_user(p_conv, v_me);
        if v_other is not null and public.is_blocked(v_me, v_other) then
            raise exception 'Cannot message a blocked user';
        end if;
    end if;

    if p_msg_type = 'text' then
        if char_length(v_body) < 1 or char_length(v_body) > 2000 then
            raise exception 'Message must be 1-2000 characters';
        end if;
        v_meta := '{}'::jsonb;
        v_preview := left(replace(v_body, E'\n', ' '), 120);
    else
        if jsonb_typeof(v_meta) <> 'object' then raise exception 'Invalid stats payload'; end if;
        if char_length(v_body) > 300 then v_body := left(v_body, 300); end if;
        v_preview := case when v_body <> '' then '[Stats] ' || left(v_body, 100) else '[Shared daily screen time]' end;
    end if;

    if p_reply_to is not null then
        if not exists (
            select 1 from public.messages rm where rm.id = p_reply_to and rm.conversation_id = p_conv
        ) then
            raise exception 'Reply target not in this conversation';
        end if;
    end if;

    insert into public.messages (conversation_id, sender_id, msg_type, body, meta, reply_to_id)
    values (p_conv, v_me, p_msg_type, v_body, v_meta, p_reply_to)
    returning id into v_msg_id;

    update public.conversations
    set last_message_at = now(), last_message_preview = v_preview
    where id = p_conv;

    update public.conversation_members
    set last_read_at = now()
    where conversation_id = p_conv and user_id = v_me;

    return v_msg_id;
end;
$$;

create or replace function public.edit_chat_message(p_msg_id uuid, p_body text)
returns void
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_body text := btrim(coalesce(p_body, ''));
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if char_length(v_body) < 1 or char_length(v_body) > 2000 then
        raise exception 'Message must be 1-2000 characters';
    end if;
    update public.messages
    set body = v_body, edited_at = now()
    where id = p_msg_id
      and sender_id = v_me
      and msg_type = 'text'
      and deleted_at is null;
    if not found then raise exception 'Cannot edit this message'; end if;
end;
$$;

create or replace function public.delete_chat_message(p_msg_id uuid)
returns void
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_conv uuid;
    v_latest uuid;
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    update public.messages
    set deleted_at = now(), body = '', meta = '{}'::jsonb
    where id = p_msg_id
      and sender_id = v_me
      and msg_type <> 'system'
      and deleted_at is null
    returning conversation_id into v_conv;

    if v_conv is null then raise exception 'Cannot delete this message'; end if;
    delete from public.message_reactions where message_id = p_msg_id;

    select m.id into v_latest
    from public.messages m
    where m.conversation_id = v_conv
    order by m.created_at desc
    limit 1;

    if v_latest = p_msg_id then
        update public.conversations set last_message_preview = 'Message deleted' where id = v_conv;
    end if;
end;
$$;

create or replace function public.toggle_message_reaction(p_msg_id uuid, p_emoji text)
returns text
language plpgsql
security definer
set search_path = public
as $$
declare
    v_me uuid := auth.uid();
    v_conv uuid;
    v_del timestamptz;
    v_emoji text := btrim(coalesce(p_emoji, ''));
begin
    if v_me is null then raise exception 'Authentication required'; end if;
    if char_length(v_emoji) < 1 or char_length(v_emoji) > 8 then raise exception 'Invalid reaction'; end if;

    select m.conversation_id, m.deleted_at into v_conv, v_del
    from public.messages m where m.id = p_msg_id;
    if v_conv is null or v_del is not null then raise exception 'Message unavailable'; end if;
    if not public.is_chat_member(v_conv, v_me) then raise exception 'Not a member'; end if;

    if exists (
        select 1 from public.message_reactions r
        where r.message_id = p_msg_id and r.user_id = v_me and r.emoji = v_emoji
    ) then
        delete from public.message_reactions
        where message_id = p_msg_id and user_id = v_me and emoji = v_emoji;
        return 'removed';
    else
        insert into public.message_reactions (message_id, user_id, emoji)
        values (p_msg_id, v_me, v_emoji);
        return 'added';
    end if;
end;
$$;

create or replace function public.mark_conversation_read(p_conv uuid)
returns void
language plpgsql
security definer
set search_path = public
as $$
begin
    if auth.uid() is null then return; end if;
    update public.conversation_members
    set last_read_at = now()
    where conversation_id = p_conv and user_id = auth.uid();
end;
$$;

-- 6) Lock down RPC execution strictly to authenticated users -----------
revoke execute on function public.is_chat_member(uuid, uuid) from public, anon;
revoke execute on function public.is_chat_owner(uuid, uuid) from public, anon;
revoke execute on function public.dm_other_user(uuid, uuid) from public, anon;
revoke execute on function public.get_or_create_dm(uuid) from public, anon;
revoke execute on function public.create_group_chat(text, text, uuid[]) from public, anon;
revoke execute on function public.add_group_member(uuid, uuid) from public, anon;
revoke execute on function public.rename_group_chat(uuid, text, text) from public, anon;
revoke execute on function public.leave_group_chat(uuid) from public, anon;
revoke execute on function public.list_my_conversations() from public, anon;
revoke execute on function public.get_conversation_members(uuid) from public, anon;
revoke execute on function public.get_chat_messages(uuid, int, timestamptz) from public, anon;
revoke execute on function public.send_chat_message(uuid, text, text, jsonb, uuid) from public, anon;
revoke execute on function public.edit_chat_message(uuid, text) from public, anon;
revoke execute on function public.delete_chat_message(uuid) from public, anon;
revoke execute on function public.toggle_message_reaction(uuid, text) from public, anon;
revoke execute on function public.mark_conversation_read(uuid) from public, anon;

grant execute on function public.get_or_create_dm(uuid) to authenticated;
grant execute on function public.create_group_chat(text, text, uuid[]) to authenticated;
grant execute on function public.add_group_member(uuid, uuid) to authenticated;
grant execute on function public.rename_group_chat(uuid, text, text) to authenticated;
grant execute on function public.leave_group_chat(uuid) to authenticated;
grant execute on function public.list_my_conversations() to authenticated;
grant execute on function public.get_conversation_members(uuid) to authenticated;
grant execute on function public.get_chat_messages(uuid, int, timestamptz) to authenticated;
grant execute on function public.send_chat_message(uuid, text, text, jsonb, uuid) to authenticated;
grant execute on function public.edit_chat_message(uuid, text) to authenticated;
grant execute on function public.delete_chat_message(uuid) to authenticated;
grant execute on function public.toggle_message_reaction(uuid, text) to authenticated;
grant execute on function public.mark_conversation_read(uuid) to authenticated;