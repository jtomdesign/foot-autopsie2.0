-- Football Autopsie — self-hosted Postgres schema (replaces Supabase).
-- All tables live in `public`. Users/sessions replace Supabase Auth.

-- gen_random_uuid() is built into Postgres 13+; no extensions required.

-- ---------------------------------------------------------------------------
-- Auth & profiles (merged: user_profiles columns live on users)
-- ---------------------------------------------------------------------------

create table if not exists users (
  id uuid primary key default gen_random_uuid(),
  email text not null unique,
  password_hash text,
  username text,
  full_name text,
  avatar_url text,
  role text not null default 'user' check (role in ('admin', 'editor', 'user')),
  last_sign_in_at timestamptz,
  created_at timestamptz not null default now()
);

create table if not exists sessions (
  token text primary key,
  user_id uuid not null references users (id) on delete cascade,
  user_agent text,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null
);
create index if not exists sessions_user_idx on sessions (user_id);

create table if not exists password_resets (
  token text primary key,
  user_id uuid not null references users (id) on delete cascade,
  expires_at timestamptz not null,
  used boolean not null default false,
  created_at timestamptz not null default now()
);

-- ---------------------------------------------------------------------------
-- Editorial: categories + posts (camelCase API fields mapped in Rust)
-- ---------------------------------------------------------------------------

create table if not exists categories (
  id bigint generated always as identity primary key,
  name text not null,
  slug text not null unique,
  color text
);

create table if not exists posts (
  id uuid primary key default gen_random_uuid(),
  title text not null,
  slug text not null unique,
  excerpt text,
  content text,
  status text not null default 'draft'
    check (status in ('draft', 'unpublished', 'published', 'scheduled')),
  category_id bigint references categories (id) on delete set null,
  author_id bigint,
  publish_at timestamptz,
  featured_image text,
  image_credit text,
  views integer not null default 0,
  reading_time integer,
  is_breaking boolean not null default false,
  title_en text,
  excerpt_en text,
  content_en text,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index if not exists posts_status_idx on posts (status);
create index if not exists posts_created_idx on posts (created_at desc);

-- ---------------------------------------------------------------------------
-- User platform
-- ---------------------------------------------------------------------------

create table if not exists user_favorites (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users (id) on delete cascade,
  entity_type text not null check (entity_type in ('team', 'player', 'competition', 'match')),
  entity_id text not null,
  entity_name text,
  entity_logo text,
  created_at timestamptz not null default now(),
  unique (user_id, entity_type, entity_id)
);
create index if not exists user_favorites_user_idx on user_favorites (user_id);

create table if not exists saved_articles (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users (id) on delete cascade,
  post_id uuid not null references posts (id) on delete cascade,
  created_at timestamptz not null default now(),
  unique (user_id, post_id)
);

create table if not exists comments (
  id uuid primary key default gen_random_uuid(),
  post_id uuid not null references posts (id) on delete cascade,
  user_id uuid not null references users (id) on delete cascade,
  parent_id uuid references comments (id) on delete cascade,
  content text not null check (char_length(content) between 1 and 2000),
  status text not null default 'published' check (status in ('published', 'hidden', 'deleted')),
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index if not exists comments_post_idx on comments (post_id);
create index if not exists comments_parent_idx on comments (parent_id);

create table if not exists match_comments (
  id uuid primary key default gen_random_uuid(),
  match_id bigint not null,
  user_id uuid not null references users (id) on delete cascade,
  parent_id uuid references match_comments (id) on delete cascade,
  content text not null check (char_length(content) between 1 and 2000),
  status text not null default 'published' check (status in ('published', 'hidden', 'deleted')),
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index if not exists match_comments_match_idx on match_comments (match_id);
create index if not exists match_comments_parent_idx on match_comments (parent_id);

create table if not exists comment_likes (
  id uuid primary key default gen_random_uuid(),
  comment_id uuid not null references comments (id) on delete cascade,
  user_id uuid not null references users (id) on delete cascade,
  created_at timestamptz not null default now(),
  unique (comment_id, user_id)
);

create table if not exists comment_reports (
  id uuid primary key default gen_random_uuid(),
  comment_id uuid not null references comments (id) on delete cascade,
  reporter_id uuid not null references users (id) on delete cascade,
  reason text not null,
  status text not null default 'open' check (status in ('open', 'reviewed', 'dismissed')),
  created_at timestamptz not null default now(),
  unique (comment_id, reporter_id)
);

create table if not exists notifications (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users (id) on delete cascade,
  type text not null,
  title text not null,
  message text,
  target_url text,
  is_read boolean not null default false,
  created_at timestamptz not null default now()
);
create index if not exists notifications_user_idx on notifications (user_id, is_read);

create table if not exists notification_preferences (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users (id) on delete cascade,
  notification_type text not null,
  enabled boolean not null default true,
  unique (user_id, notification_type)
);

create table if not exists contact_messages (
  id uuid primary key default gen_random_uuid(),
  name text not null,
  email text not null,
  subject text,
  message text not null,
  created_at timestamptz not null default now()
);

create table if not exists page_views (
  id bigint generated always as identity primary key,
  path text not null,
  referrer text,
  session_id uuid,
  user_agent text,
  created_at timestamptz not null default now()
);
create index if not exists page_views_created_idx on page_views (created_at desc);
create index if not exists page_views_session_idx on page_views (session_id);
create index if not exists page_views_path_idx on page_views (path);

-- ---------------------------------------------------------------------------
-- Fantasy
-- ---------------------------------------------------------------------------

create table if not exists fantasy_comps (
  id bigint generated always as identity primary key,
  api_league_id integer not null unique,
  name text not null,
  country text,
  logo text,
  enabled boolean not null default true,
  created_at timestamptz not null default now()
);

insert into fantasy_comps (api_league_id, name, country) values
  (39,  'Premier League', 'England'),
  (140, 'LaLiga',         'Spain'),
  (61,  'Ligue 1',        'France'),
  (78,  'Bundesliga',     'Germany')
on conflict (api_league_id) do nothing;

create table if not exists fantasy_seasons (
  id bigint generated always as identity primary key,
  comp_id bigint not null references fantasy_comps (id) on delete cascade,
  api_season integer not null,
  name text not null,
  budget double precision not null default 100.0,
  squad_size integer not null default 15,
  gk_count integer not null default 2,
  def_count integer not null default 5,
  mid_count integer not null default 5,
  fwd_count integer not null default 3,
  max_per_club integer not null default 3,
  free_transfers integer not null default 1,
  max_saved_transfers integer not null default 5,
  extra_transfer_cost integer not null default 4,
  status text not null default 'draft'
    check (status in ('draft','active','completed','archived')),
  starts_at timestamptz,
  ends_at timestamptz,
  created_at timestamptz not null default now(),
  unique (comp_id, api_season)
);

create table if not exists fantasy_gameweeks (
  id bigint generated always as identity primary key,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  number integer not null,
  deadline timestamptz,
  status text not null default 'upcoming'
    check (status in ('upcoming','open','deadline_passed','live','processing','completed')),
  fixture_ids bigint[] not null default '{}',
  created_at timestamptz not null default now(),
  unique (season_id, number)
);

create table if not exists fantasy_players (
  id bigint generated always as identity primary key,
  api_player_id integer not null unique,
  api_league_id integer,
  name text not null,
  position text not null check (position in ('G','D','M','F')),
  club_api_id integer,
  club_name text,
  club_logo text,
  photo text,
  nationality text,
  enabled boolean not null default true,
  price double precision not null default 4.5,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index if not exists fantasy_players_pos_idx on fantasy_players (position) where enabled;
create index if not exists fantasy_players_club_idx on fantasy_players (club_api_id);
create index if not exists fantasy_players_league_idx on fantasy_players (api_league_id) where enabled;

create table if not exists fantasy_player_stats (
  id bigint generated always as identity primary key,
  player_id bigint not null references fantasy_players (id) on delete cascade,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  gw integer not null,
  fixture_id bigint,
  minutes integer not null default 0,
  goals integer not null default 0,
  assists integer not null default 0,
  yellow integer not null default 0,
  red integer not null default 0,
  clean_sheet boolean not null default false,
  saves integer not null default 0,
  penalty_saves integer not null default 0,
  penalty_missed integer not null default 0,
  own_goals integer not null default 0,
  conceded integer not null default 0,
  points double precision not null default 0,
  status text not null default 'provisional'
    check (status in ('provisional','confirmed')),
  computed_at timestamptz not null default now(),
  unique (player_id, season_id, fixture_id)
);
create index if not exists fantasy_player_stats_lookup
  on fantasy_player_stats (player_id, season_id, gw);

create table if not exists fantasy_teams (
  id bigint generated always as identity primary key,
  user_id uuid not null references users (id) on delete cascade,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  name text not null,
  badge text,
  budget double precision not null,
  total_points double precision not null default 0,
  free_transfers integer not null default 1,
  transfers_made integer not null default 0,
  free_transfers_gw integer,
  created_at timestamptz not null default now(),
  unique (user_id, season_id)
);

create table if not exists fantasy_team_players (
  id bigint generated always as identity primary key,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  player_id bigint not null references fantasy_players (id) on delete cascade,
  price_paid double precision not null,
  created_at timestamptz not null default now(),
  unique (team_id, player_id)
);
create index if not exists fantasy_team_players_team_idx on fantasy_team_players (team_id);
create index if not exists fantasy_team_players_player_idx on fantasy_team_players (player_id);

create table if not exists fantasy_lineups (
  id bigint generated always as identity primary key,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  player_id bigint not null references fantasy_players (id) on delete cascade,
  gw integer not null,
  slot text not null default 'bench',
  bench_order integer,
  is_captain boolean not null default false,
  is_vc boolean not null default false,
  auto_subbed boolean not null default false,
  unique (team_id, player_id, gw)
);

create table if not exists fantasy_transfers (
  id bigint generated always as identity primary key,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  gw integer not null,
  out_player_id bigint references fantasy_players (id),
  in_player_id bigint not null references fantasy_players (id),
  price_in double precision not null,
  price_out double precision not null default 0,
  points_deduction integer not null default 0,
  free_transfer boolean not null default false,
  created_at timestamptz not null default now()
);
create index if not exists fantasy_transfers_team_idx on fantasy_transfers (team_id, season_id, gw);

create table if not exists fantasy_manager_points (
  id bigint generated always as identity primary key,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  gw integer not null,
  points double precision not null default 0,
  rank_overall integer,
  rank_gw integer,
  unique (team_id, season_id, gw)
);

create table if not exists fantasy_scoring_rules (
  id integer primary key default 1 check (id = 1),
  rules jsonb not null,
  updated_at timestamptz not null default now(),
  updated_by uuid
);

insert into fantasy_scoring_rules (id, rules) values (1, '{
  "appear_under_60": 1, "appear_60_plus": 2,
  "goal": {"G": 10, "D": 6, "M": 5, "F": 4},
  "assist": 3, "clean_sheet": {"G": 4, "D": 4, "M": 1, "F": 0},
  "saves_per_point": 3, "penalty_save": 5,
  "penalty_miss": -2, "yellow": -1, "red": -3, "own_goal": -2,
  "conceded_per_point": 2, "conceded_positions": ["G","D"],
  "captain_multiplier": 2
}'::jsonb)
on conflict (id) do nothing;

create table if not exists fantasy_leagues (
  id bigint generated always as identity primary key,
  season_id bigint not null references fantasy_seasons (id) on delete cascade,
  name text not null,
  description text,
  type text not null default 'private'
    check (type in ('public_global','public_country','private','h2h')),
  country text,
  invite_code text unique,
  owner_id uuid references users (id) on delete set null,
  max_members integer,
  is_active boolean not null default true,
  created_at timestamptz not null default now()
);
create index if not exists fantasy_leagues_season_idx on fantasy_leagues (season_id, is_active);
create index if not exists fantasy_leagues_code_idx on fantasy_leagues (invite_code) where invite_code is not null;

create table if not exists fantasy_league_members (
  id bigint generated always as identity primary key,
  league_id bigint not null references fantasy_leagues (id) on delete cascade,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  joined_at timestamptz not null default now(),
  unique (league_id, team_id)
);
create index if not exists fantasy_league_members_league_idx on fantasy_league_members (league_id);
create index if not exists fantasy_league_members_team_idx on fantasy_league_members (team_id);

create table if not exists fantasy_h2h_fixtures (
  id bigint generated always as identity primary key,
  league_id bigint not null references fantasy_leagues (id) on delete cascade,
  gw integer not null,
  home_team_id bigint not null references fantasy_teams (id) on delete cascade,
  away_team_id bigint not null references fantasy_teams (id) on delete cascade,
  home_points double precision,
  away_points double precision,
  status text not null default 'scheduled'
    check (status in ('scheduled','live','completed')),
  created_at timestamptz not null default now(),
  unique (league_id, gw, home_team_id, away_team_id)
);

create table if not exists fantasy_achievements (
  id bigint generated always as identity primary key,
  code text not null unique,
  name_fr text not null,
  name_en text,
  description_fr text,
  icon text not null default 'trophy',
  sort integer not null default 0
);

insert into fantasy_achievements (code, name_fr, name_en, description_fr, icon, sort) values
  ('first_team',   'Première équipe',      'First Team',        'Vous avez créé votre première équipe fantasy.', 'team', 1),
  ('first_points', 'Premiers points',      'First Points',      'Votre équipe a marqué ses premiers points.', 'star', 2),
  ('gw_win',       'Journée gagnée',       'Gameweek Win',      'Vous avez terminé dans le top 10 d''une journée.', 'medal', 3),
  ('top100',       'Top 100',              'Top 100',           'Votre équipe est dans le top 100 global.', 'crown', 4),
  ('captain_god',  'Capitaine en or',      'Golden Captain',    'Votre capitaine a marqué 15+ points sur une journée.', 'crown', 5),
  ('sharpshooter', 'Buteur',               'Sharpshooter',      'Un de vos joueurs a marqué un triplé.', 'ball', 6),
  ('league_champ', 'Champion de ligue',    'League Champion',   'Vous avez terminé premier d''une ligue privée.', 'trophy', 7),
  ('century',      'Centurion',            'Centurion',         'Votre équipe a dépassé 100 points sur la saison.', 'flame', 8)
on conflict (code) do nothing;

create table if not exists fantasy_manager_achievements (
  id bigint generated always as identity primary key,
  team_id bigint not null references fantasy_teams (id) on delete cascade,
  achievement_id bigint not null references fantasy_achievements (id) on delete cascade,
  unlocked_at timestamptz not null default now(),
  unique (team_id, achievement_id)
);

create table if not exists fantasy_stories (
  id bigint generated always as identity primary key,
  user_id uuid not null references users (id) on delete cascade,
  team_id bigint references fantasy_teams (id) on delete cascade,
  season_id bigint references fantasy_seasons (id) on delete cascade,
  text text not null,
  image_url text,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default (now() + interval '24 hours')
);
create index if not exists fantasy_stories_expiry_idx on fantasy_stories (expires_at);

create table if not exists fantasy_story_views (
  id bigint generated always as identity primary key,
  story_id bigint not null references fantasy_stories (id) on delete cascade,
  user_id uuid not null references users (id) on delete cascade,
  seen_at timestamptz not null default now(),
  unique (story_id, user_id)
);

create table if not exists fantasy_story_reactions (
  id bigint generated always as identity primary key,
  story_id bigint not null references fantasy_stories (id) on delete cascade,
  user_id uuid not null references users (id) on delete cascade,
  emoji text not null,
  created_at timestamptz not null default now(),
  unique (story_id, user_id)
);

create table if not exists fantasy_challenges (
  id bigint generated always as identity primary key,
  season_id bigint references fantasy_seasons (id) on delete cascade,
  title text not null,
  description text,
  reward text,
  starts_at timestamptz not null default now(),
  ends_at timestamptz,
  is_active boolean not null default true,
  created_at timestamptz not null default now()
);
