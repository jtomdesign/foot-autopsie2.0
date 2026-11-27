# Football Autopsie

Plateforme média et statistiques football en français : actualités, matchs en
direct, classements, équipes, joueurs et dashboard éditorial complet.

## Stack

- React 19 + Vite + Tailwind CSS v4
- React Query (data fetching, cache, auto-refresh des scores live)
- Redux Toolkit (session utilisateur)
- **Backend : Rust (axum + sqlx) + PostgreSQL** — `server/` (crate `fa-server`)
- Stockage fichiers : S3/R2 ou disque local (`STORAGE_DIR`)
- API-Football via API-Sports (fixtures, live, standings, teams, players)
- Tiptap (éditeur riche d'articles)

## Architecture

Le serveur Rust (`server/`) sert à la fois l'API `/api/*` et le frontend
statique (`STATIC_DIR`, build Vite). En dev, Vite proxifie `/api/*` vers
`localhost:8080` (voir `vite.config.js`, surchargeable via `DEV_API_TARGET`).

```
server/
  migrations/0001_init.sql   # schéma consolidé (sqlx migrate)
  src/
    main.rs                  # routes, static files, cron
    config.rs                # env config
    auth.rs                  # argon2 + session cookie / Bearer, extractors
    storage.rs               # uploads S3 ou local + /api/files/*
    posts.rs                 # articles, catégories, OG, sitemap
    user_api.rs              # profil, favoris, commentaires, admin
    fantasy*.rs              # fantasy football (scoring, sync, admin)
    football.rs              # proxy API-Football
    ai.rs                    # proxy AI chat
```

## Configuration

```bash
cp .env.example .env
```

Variables principales :

- `DATABASE_URL` — Postgres
- `FOOTBALL_API_KEY` / `FOOTBALL_API_HOST` — API-Sports
- `S3_*` — stockage objet (optionnel ; sinon `STORAGE_DIR` local)
- `SMTP_URL` / `SMTP_FROM` — emails (reset password, contact)
- `AI_API_KEY` / `AI_BASE_URL` / `AI_MODEL` — assistant IA
- `CRON_SECRET` — protège les endpoints cron (`/api/cron/*`)

## Développement

```bash
# Terminal 1 — base + API
cd server && cargo run            # http://localhost:8080

# Terminal 2 — frontend (proxy /api -> :8080)
npm run dev                       # http://localhost:5173
```

## Docker (production)

```bash
docker compose up --build
```

L'image build le frontend (node) puis le backend Rust et sert les deux sur le
port `8080`. Postgres et le stockage tournent dans le compose.

## Scripts

```bash
npm run dev      # serveur de dev Vite
npm run build    # build production (→ dist/)
npm run lint     # eslint
cd server && cargo test / cargo check
```

## Notes

- Les migrations SQL sont appliquées automatiquement au démarrage (sqlx).
- Les endpoints cron (`/api/cron/fantasy-sync`, scoring) sont appelables en
  HTTP avec `Authorization: Bearer $CRON_SECRET` ou planifiés en interne via
  `FANTASY_SYNC_INTERVAL_MIN`.
- `middleware.js` (Edge) injecte les balises Open Graph pour les bots sur
  `/news/:slug` en interrogeant `/api/og/:slug`.
- Les données football proviennent d'API-Football ; les écrans affichent des
  états vides quand la donnée n'est pas disponible.
- Les matchs en direct se rafraîchissent automatiquement toutes les 30 s.
