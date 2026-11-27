import { api } from "./api";
import { getSessionUser } from "./auth";

const uid = async () => (await getSessionUser())?.id ?? null;

// ---------- Lookups ----------

export const getFantasyComps = async () => {
  return (await api.get("/api/fantasy/comps")) ?? [];
};

export const getFantasySeason = async seasonId => {
  return api.get(`/api/fantasy/seasons/${seasonId}`);
};

export const getActiveGameweek = async seasonId => {
  return api.get(`/api/fantasy/gameweeks/active?season_id=${seasonId}`);
};

export const getSeasonGameweeks = async seasonId => {
  return (await api.get(`/api/fantasy/gameweeks?season_id=${seasonId}`)) ?? [];
};

// API league id + api-sports season year for a fantasy season
export const getSeasonApiInfo = async seasonId => {
  const data = await api.get(`/api/fantasy/seasons/${seasonId}/api-info`);
  return {
    apiSeason: data?.apiSeason ?? null,
    apiLeagueId: data?.apiLeagueId ?? null,
  };
};

const FINISHED = new Set(["FT", "AET", "PEN", "AWD", "WO"]);
const LIVE = new Set(["1H", "HT", "2H", "ET", "BT", "P", "INT"]);

// Round number of the matchweek currently being played (or next to be played)
// according to real API-Football fixtures.
export const getCurrentApiRound = async (apiLeagueId, apiSeason) => {
  try {
    const { footballApi } = await import("./football/client");
    const fixtures = await footballApi("/fixtures", {
      league: apiLeagueId,
      season: apiSeason,
      next: 100,
    });
    const pending = (fixtures ?? [])
      .filter(f => !FINISHED.has(f?.fixture?.status?.short))
      .sort((a, b) => {
        const la = LIVE.has(a?.fixture?.status?.short) ? 0 : 1;
        const lb = LIVE.has(b?.fixture?.status?.short) ? 0 : 1;
        if (la !== lb) return la - lb;
        return new Date(a.fixture.date) - new Date(b.fixture.date);
      });
    const round = pending[0]?.league?.round;
    const m = String(round ?? "").match(/(\d+)\s*$/);
    return m ? Number(m[1]) : null;
  } catch {
    return null;
  }
};

export const getScoringRules = async () => {
  const data = await api.get("/api/fantasy/rules");
  return data?.rules ?? null;
};

// ---------- Players ----------

export const searchFantasyPlayers = async ({
  seasonId,
  apiLeagueId,
  position,
  clubApiId,
  minPrice,
  maxPrice,
  search,
  sort = "points",
  limit = 60,
  offset = 0,
} = {}) => {
  const params = new URLSearchParams();
  if (seasonId) params.set("season_id", seasonId);
  if (apiLeagueId) params.set("api_league_id", apiLeagueId);
  if (position) params.set("position", position);
  if (clubApiId) params.set("club_api_id", clubApiId);
  if (minPrice != null) params.set("min_price", minPrice);
  if (maxPrice != null) params.set("max_price", maxPrice);
  if (search?.trim()) params.set("search", search.trim());
  params.set("sort", sort);
  params.set("limit", limit);
  params.set("offset", offset);
  return api.get(`/api/fantasy/players?${params}`);
};

// ---------- My team ----------

export const getMyTeam = async seasonId => {
  if (!(await uid())) return null;
  return api.get(`/api/fantasy/my-team?season_id=${seasonId}`);
};

export const getTeamSquad = async teamId => {
  return (await api.get(`/api/fantasy/teams/${teamId}/squad`)) ?? [];
};

export const getLeaderboard = async ({ seasonId, limit = 50, gw } = {}) => {
  const params = new URLSearchParams({ season_id: seasonId, limit });
  if (gw != null) params.set("gw", gw);
  return (await api.get(`/api/fantasy/leaderboard?${params}`)) ?? [];
};

// ---------- Mutations ----------

export const fantasyCreateTeam = async ({ seasonId, name, badge, playerIds }) => {
  return api.post("/api/fantasy/teams", { seasonId, name, badge, playerIds });
};

export const fantasyTransfer = async ({ teamId, outPlayerId, inPlayerId }) => {
  return api.post(`/api/fantasy/teams/${teamId}/transfer`, {
    outPlayerId, inPlayerId,
  });
};

export const fantasySetLineup = async ({
  teamId, gw, starters, benchOrder, captain, vc,
}) => {
  await api.post(`/api/fantasy/teams/${teamId}/lineup`, {
    gw, starters, benchOrder, captain, vc: vc ?? null,
  });
};

export const getMyPoints = async ({ seasonId, teamId, gw }) => {
  const params = new URLSearchParams({ season_id: seasonId });
  if (teamId) params.set("team_id", teamId);
  if (gw != null) params.set("gw", gw);
  return (await api.get(`/api/fantasy/points?${params}`)) ?? [];
};

export const getPlayerGameweekPoints = async ({ playerIds, seasonId }) => {
  if (!playerIds?.length) return [];
  return (
    (await api.get(
      `/api/fantasy/player-stats?season_id=${seasonId}&player_ids=${playerIds.join(",")}`,
    )) ?? []
  );
};

// ---------- Admin ----------

export const syncFantasyPlayers = async ({ compApiLeagueId, apiSeason }) => {
  const res = await api.post("/api/admin/fantasy/sync-players", {
    compApiLeagueId, apiSeason,
  });
  return Number(res?.synced ?? 0);
};

export const fantasyAdminOverview = async () => {
  return api.get("/api/admin/fantasy/overview");
};

export const fantasyAdminCreateSeason = async ({ compId, apiSeason, name }) => {
  return api.post("/api/admin/fantasy/seasons", { compId, apiSeason, name });
};

export const fantasyAdminSetSeasonStatus = async (id, status) => {
  await api.patch(`/api/admin/fantasy/seasons/${id}`, { status });
};

export const fantasyAdminCreateGameweek = async ({ seasonId, number, deadline }) => {
  return api.post("/api/admin/fantasy/gameweeks", {
    seasonId, number, deadline: new Date(deadline).toISOString(),
  });
};

export const fantasyAdminSetGwStatus = async (id, status) => {
  await api.patch(`/api/admin/fantasy/gameweeks/${id}`, { status });
};

export const fantasyAdminLoadFixtures = async gwId => {
  return api.post(`/api/admin/fantasy/gameweeks/${gwId}/fixtures`, {});
};

export const fantasyAdminListChallenges = async () => {
  return (await api.get("/api/admin/fantasy/challenges")) ?? [];
};

export const fantasyAdminCreateChallenge = async ({ seasonId, title, description, reward, endsAt }) => {
  return api.post("/api/admin/fantasy/challenges", {
    seasonId, title, description, reward,
    endsAt: endsAt ? new Date(endsAt).toISOString() : null,
  });
};

export const fantasyAdminDeleteChallenge = async id => {
  await api.delete(`/api/admin/fantasy/challenges/${id}`);
};

export const fantasyAdminListLeagues = async () => {
  return (await api.get("/api/admin/fantasy/leagues")) ?? [];
};

export const fantasyAdminListTeams = async () => {
  return (await api.get("/api/admin/fantasy/teams")) ?? [];
};

export const fantasyAdminDeleteLeague = async id => {
  await api.delete(`/api/admin/fantasy/leagues/${id}`);
};

export const fantasyAdminDeleteTeam = async id => {
  await api.delete(`/api/admin/fantasy/teams/${id}`);
};

export const fantasyAdminSearchPlayers = async q => {
  if (!q?.trim()) return [];
  return (await api.get(`/api/admin/fantasy/players?q=${encodeURIComponent(q.trim())}`)) ?? [];
};

export const fantasyAdminUpdatePlayer = async (id, patch) => {
  await api.patch(`/api/admin/fantasy/players/${id}`, patch);
};

export const fantasyAdminGetRules = async () => {
  const data = await api.get("/api/admin/fantasy/rules");
  return data?.rules ?? null;
};

export const fantasyAdminPutRules = async rules => {
  await api.put("/api/admin/fantasy/rules", { rules });
};

export const fantasyRunPointsSync = async () => {
  return api.post("/api/fantasy/sync", {});
};

// ---------- Leagues ----------

export const getFantasyLeagues = async seasonId => {
  return (await api.get(`/api/fantasy/leagues?season_id=${seasonId}`)) ?? [];
};

export const getLeagueDetail = async leagueId => {
  return api.get(`/api/fantasy/leagues/${leagueId}`);
};

export const createFantasyLeague = async ({ seasonId, name, description, type, maxMembers }) => {
  return api.post("/api/fantasy/leagues", { seasonId, name, description, type, maxMembers });
};

export const joinFantasyLeague = async identifier => {
  return api.post("/api/fantasy/leagues/join", { identifier });
};

export const leaveFantasyLeague = async leagueId => {
  await api.post(`/api/fantasy/leagues/${leagueId}/leave`, {});
};

export const generateH2H = async (leagueId, gw) => {
  return api.post(`/api/fantasy/leagues/${leagueId}/h2h`, { gw });
};

export const getLeagueTable = async (leagueId, gw) => {
  const q = gw != null ? `?gw=${gw}` : "";
  return (await api.get(`/api/fantasy/leagues/${leagueId}/table${q}`)) ?? [];
};

// ---------- Stories ----------

export const getFantasyStories = async () => {
  return (await api.get("/api/fantasy/stories")) ?? [];
};

export const createFantasyStory = async ({ text, imageUrl, teamId, seasonId }) => {
  await api.post("/api/fantasy/stories", { text, imageUrl, teamId, seasonId });
};

export const deleteFantasyStory = async storyId => {
  await api.delete(`/api/fantasy/stories/${storyId}`);
};

export const markStoryViewed = async storyId => {
  if (!(await uid())) return;
  await api.post(`/api/fantasy/stories/${storyId}/view`, {}).catch(() => {});
};

export const reactToStory = async (storyId, emoji) => {
  await api.post(`/api/fantasy/stories/${storyId}/react`, { emoji });
};

// ---------- Achievements ----------

export const getAchievements = async () => {
  return api.get("/api/fantasy/achievements");
};

export const checkAchievements = async teamId => {
  return api.post(`/api/fantasy/teams/${teamId}/check-achievements`, {});
};

// ---------- Challenges ----------

export const getChallenges = async seasonId => {
  const q = seasonId ? `?season_id=${seasonId}` : "";
  return (await api.get(`/api/fantasy/challenges${q}`)) ?? [];
};
