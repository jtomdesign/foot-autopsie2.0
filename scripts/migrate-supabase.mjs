#!/usr/bin/env node
// ============================================================================
// One-time migration: Supabase Postgres -> local fa-server Postgres.
// Replaces scripts/migrate-from-supabase.sql (postgres_fdw isn't available in
// minimal Postgres builds).
//
// USAGE
//   SUPABASE_DATABASE_URL="postgres://postgres.<ref>:<password>@<pooler-host>:5432/postgres" \
//   DATABASE_URL="postgres://postgres@localhost:5433/football_autopsie" \
//   node scripts/migrate-supabase.mjs
//
// Get SUPABASE_DATABASE_URL from Supabase Dashboard → Project Settings →
// Database → Connection string (Session pooler, port 5432). SSL is enabled
// automatically. The local DATABASE_URL defaults to the dev database.
//
// Re-running requires a fresh local database (duplicate key errors otherwise).
// ============================================================================

import pg from "pg";

const { Client } = pg;

const SUPABASE_URL = process.env.SUPABASE_DATABASE_URL;
const LOCAL_URL =
  process.env.DATABASE_URL ??
  "postgres://postgres@localhost:5433/football_autopsie";

if (!SUPABASE_URL) {
  console.error("Missing SUPABASE_DATABASE_URL — see header comments.");
  process.exit(1);
}

const remote = new Client({
  connectionString: SUPABASE_URL,
  ssl: { rejectUnauthorized: false },
});
const local = new Client({ connectionString: LOCAL_URL });

const q = (c, sql, params) => c.query(sql, params);

async function fetchAll(client, sql) {
  const res = await client.query(sql);
  return res.rows;
}

const num = v => (v == null ? null : Number(v));
const str = v => (v == null ? "" : String(v));

/** Insert rows with explicit column list; `overriding` for identity columns. */
async function insertRows(table, columns, rows, { overriding = false, conflict = "do nothing" } = {}) {
  if (!rows.length) return 0;
  const CHUNK = 500;
  let done = 0;
  for (let i = 0; i < rows.length; i += CHUNK) {
    const slice = rows.slice(i, i + CHUNK);
    const values = [];
    const params = [];
    slice.forEach((r, ri) => {
      columns.forEach((col, ci) => {
        let v = r[col];
        if (v instanceof Date) v = v.toISOString();
        if (typeof v === "object" && v !== null && !Array.isArray(v)) v = JSON.stringify(v);
        params.push(v);
        values.push(`$${ri * columns.length + ci + 1}`);
      });
    });
    const tuples = slice
      .map((_, ri) => `(${columns.map((_, ci) => `$${ri * columns.length + ci + 1}`).join(",")})`)
      .join(",");
    const sql =
      `insert into ${table} (${columns.join(",")})` +
      (overriding ? " overriding system value" : "") +
      ` values ${tuples} on conflict ${conflict}`;
    await q(local, sql, params);
    done += slice.length;
  }
  return done;
}

async function setval(table) {
  // only bigint identity tables have a sequence; uuid tables don't
  const { rows } = await q(local, `select pg_get_serial_sequence($1, 'id') as seq`, [table]);
  if (rows[0].seq) {
    await q(local, `select setval($1, (select coalesce(max(id), 1) from ${table}))`, [rows[0].seq]);
  }
}

async function copy(table, columns, { overriding = false, transform = r => r, filter = null } = {}) {
  let rows = (await fetchAll(remote, `select * from ${table}`)).map(transform);
  if (filter) rows = rows.filter(filter);
  const n = await insertRows(table, columns, rows, { overriding });
  if (overriding) await setval(table);
  console.log(`  ${table}: ${n} rows`);
  return n;
}

const STATUS = allowed => r => ({
  ...r,
  status: allowed.includes(r.status) ? r.status : allowed[0],
});

async function main() {
  console.log("connecting…");
  await remote.connect();
  await local.connect();
  console.log("connected.\n");

  // ---------- users (auth.users + user_profiles) ----------
  console.log("users:");
  const authUsers = await fetchAll(
    remote,
    `select id, email, encrypted_password, created_at, deleted_at from auth.users`,
  );
  const profiles = await fetchAll(remote, `select * from user_profiles`);
  const profById = new Map(profiles.map(p => [String(p.id), p]));
  const users = authUsers
    .filter(u => u.email && !u.deleted_at)
    .map(u => {
      const p = profById.get(String(u.id)) ?? {};
      return {
        id: u.id,
        email: String(u.email).toLowerCase(),
        password_hash: u.encrypted_password || null,
        username: p.username ?? null,
        full_name: p.full_name ?? null,
        avatar_url: p.avatar_url ?? null,
        role: p.role === "admin" ? "admin" : p.role === "editor" ? "editor" : "user",
        created_at: u.created_at,
      };
    });
  const un = await insertRows(
    "users",
    ["id", "email", "password_hash", "username", "full_name", "avatar_url", "role", "created_at"],
    users,
  );
  console.log(`  users: ${un} rows`);
  // FK safety: remote rows may reference auth users we skipped (deleted_at).
  const localUserIds = new Set(
    (await q(local, `select id from users`)).rows.map(r => String(r.id)),
  );
  const ownedBy = col => r => localUserIds.has(String(r[col]));

  // ---------- categories + posts (camelCase source columns, renamed tables) ----------
  console.log("categories:");

  // categories
  {
    const rows = (await fetchAll(remote, `select * from "Categories"`)).map(c => ({
      id: c.id, name: c.name, slug: c.slug, color: c.color ?? null,
    }));
    const n = await insertRows("categories", ["id", "name", "slug", "color"], rows, { overriding: true });
    await setval("categories");
    console.log(`  categories: ${n} rows`);
  }

  // posts
  {
    const rows = (await fetchAll(remote, `select * from "Posts"`)).map(p => ({
      id: p.id,
      title: str(p.title),
      slug: str(p.slug) || String(p.id),
      excerpt: p.excerpt ?? null,
      content: p.content ?? null,
      status: ["draft", "unpublished", "published", "scheduled"].includes(p.status) ? p.status : "draft",
      category_id: num(p.categoryId),
      author_id: num(p.authorId),
      publish_at: p.publishAt ?? null,
      featured_image: p.featuredImage ?? null,
      image_credit: p.imageCredit ?? null,
      views: num(p.views) ?? 0,
      reading_time: p.readingTime && /^\s*\d+/.test(String(p.readingTime))
        ? parseInt(String(p.readingTime).match(/^\s*(\d+)/)[1], 10)
        : null,
      is_breaking: !!p.isBreaking,
      title_en: p.title_en ?? null,
      excerpt_en: p.excerpt_en ?? null,
      content_en: p.content_en ?? null,
      created_at: p.created_at ?? new Date().toISOString(),
    }));
    const n = await insertRows(
      "posts",
      ["id","title","slug","excerpt","content","status","category_id","author_id",
       "publish_at","featured_image","image_credit","views","reading_time",
       "is_breaking","title_en","excerpt_en","content_en","created_at"],
      rows,
    );
    console.log(`  posts: ${n} rows`);
  }

  // ---------- user data ----------
  console.log("user data:");
  await copy("user_favorites", ["id","user_id","entity_type","entity_id","entity_name","entity_logo","created_at"], { filter: ownedBy("user_id") });
  await copy("saved_articles", ["id","user_id","post_id","created_at"], { filter: ownedBy("user_id") });
  await copy("comments", ["id","post_id","user_id","parent_id","content","status","created_at","updated_at"], {
    overriding: true,
    transform: STATUS(["published", "hidden", "deleted"]),
    filter: ownedBy("user_id"),
  });
  await copy("match_comments", ["id","match_id","user_id","parent_id","content","status","created_at","updated_at"], {
    overriding: true,
    transform: STATUS(["published", "hidden", "deleted"]),
    filter: ownedBy("user_id"),
  });
  await copy("comment_likes", ["id","comment_id","user_id","created_at"], { filter: ownedBy("user_id") });
  await copy("comment_reports", ["id","comment_id","reporter_id","reason","status","created_at"], {
    overriding: true,
    transform: r => ({ ...r, status: ["open","reviewed","dismissed"].includes(r.status) ? r.status : "open" }),
    filter: ownedBy("reporter_id"),
  });
  await copy("notifications", ["id","user_id","type","title","message","target_url","is_read","created_at"], { overriding: true, filter: ownedBy("user_id") });
  await copy("notification_preferences", ["id","user_id","notification_type","enabled"], { filter: ownedBy("user_id") });
  await copy("contact_messages", ["id","name","email","subject","message","created_at"], { overriding: true });
  await copy("page_views", ["id","path","referrer","session_id","user_agent","created_at"], { overriding: true });

  // ---------- fantasy ----------
  console.log("fantasy:");
  await q(local, `delete from fantasy_comps`);
  await copy("fantasy_comps", ["id","api_league_id","name","country","logo","enabled","created_at"], { overriding: true });
  await q(local, `insert into fantasy_comps (api_league_id, name, country) values
    (39,'Premier League','England'),(140,'LaLiga','Spain'),(61,'Ligue 1','France'),(78,'Bundesliga','Germany')
    on conflict (api_league_id) do nothing`);

  await copy("fantasy_seasons",
    ["id","comp_id","api_season","name","budget","squad_size","gk_count","def_count","mid_count","fwd_count",
     "max_per_club","free_transfers","max_saved_transfers","extra_transfer_cost","status","starts_at","ends_at","created_at"],
    { overriding: true, transform: STATUS(["draft","active","completed","archived"]) });

  await copy("fantasy_gameweeks", ["id","season_id","number","deadline","status","fixture_ids","created_at"], {
    overriding: true,
    transform: r => ({
      ...r,
      status: ["upcoming","open","deadline_passed","live","processing","completed"].includes(r.status) ? r.status : "upcoming",
      fixture_ids: r.fixture_ids ?? "{}",
    }),
  });

  await copy("fantasy_players",
    ["id","api_player_id","api_league_id","name","position","club_api_id","club_name","club_logo","photo",
     "nationality","enabled","price","created_at","updated_at"],
    {
      overriding: true,
      transform: r => ({
        ...r,
        position: ["G","D","M","F"].includes(r.position) ? r.position : "M",
        updated_at: r.updated_at ?? r.created_at,
      }),
    });

  await copy("fantasy_player_stats",
    ["id","player_id","season_id","gw","fixture_id","minutes","goals","assists","yellow","red","clean_sheet",
     "saves","penalty_saves","penalty_missed","own_goals","conceded","points","status","computed_at"],
    { overriding: true, transform: r => ({ ...r, status: r.status === "confirmed" ? "confirmed" : "provisional" }) });

  await copy("fantasy_teams",
    ["id","user_id","season_id","name","badge","budget","total_points","free_transfers","transfers_made","free_transfers_gw","created_at"],
    { overriding: true, filter: ownedBy("user_id") });

  // team-scoped tables must only reference teams that survived the user filter
  const localTeamIds = new Set(
    (await q(local, `select id from fantasy_teams`)).rows.map(r => String(r.id)),
  );
  const ownedTeam = r => localTeamIds.has(String(r.team_id));

  await copy("fantasy_team_players", ["id","team_id","player_id","price_paid","created_at"], { overriding: true, filter: ownedTeam });

  await copy("fantasy_lineups",
    ["id","team_id","player_id","gw","slot","bench_order","is_captain","is_vc","auto_subbed"],
    { overriding: true, filter: ownedTeam, transform: r => ({ ...r, slot: r.slot ?? "bench" }) });

  await copy("fantasy_transfers",
    ["id","team_id","season_id","gw","out_player_id","in_player_id","price_in","price_out",
     "points_deduction","free_transfer","created_at"],
    { overriding: true, filter: ownedTeam });

  await copy("fantasy_manager_points", ["id","team_id","season_id","gw","points","rank_overall","rank_gw"], { overriding: true, filter: ownedTeam });

  {
    const rows = await fetchAll(remote, `select * from fantasy_scoring_rules`);
    for (const r of rows) {
      await q(local,
        `insert into fantasy_scoring_rules (id, rules, updated_at, updated_by) values ($1,$2,$3,$4)
         on conflict (id) do update set rules = excluded.rules, updated_at = excluded.updated_at`,
        [r.id, typeof r.rules === "object" ? JSON.stringify(r.rules) : r.rules, r.updated_at, r.updated_by]);
    }
    console.log(`  fantasy_scoring_rules: ${rows.length} rows`);
  }

  await copy("fantasy_leagues",
    ["id","season_id","name","description","type","country","invite_code","owner_id","max_members","is_active","created_at"],
    {
      overriding: true,
      transform: r => ({
        ...r,
        type: ["public_global","public_country","private","h2h"].includes(r.type) ? r.type : "private",
        owner_id: r.owner_id && localUserIds.has(String(r.owner_id)) ? r.owner_id : null,
      }),
    });

  await copy("fantasy_league_members", ["id","league_id","team_id","joined_at"], { overriding: true, filter: ownedTeam });

  await copy("fantasy_h2h_fixtures",
    ["id","league_id","gw","home_team_id","away_team_id","home_points","away_points","status","created_at"],
    {
      overriding: true,
      transform: STATUS(["scheduled","live","completed"]),
      filter: r => localTeamIds.has(String(r.home_team_id)) && localTeamIds.has(String(r.away_team_id)),
    });

  // ---------- verify ----------
  console.log("\nverification:");
  for (const t of ["users","posts","categories","comments","fantasy_players","fantasy_teams","fantasy_seasons"]) {
    const { rows } = await q(local, `select count(*)::int as c from ${t}`);
    console.log(`  ${t}: ${rows[0].c}`);
  }

  await remote.end();
  await local.end();
  console.log("\ndone.");
}

main().catch(e => {
  console.error("\nFAILED:", e.message);
  process.exit(1);
});
