import React, { useMemo, useState } from "react";
import toast from "react-hot-toast";
import {
  fantasyAdminOverview as loadCountsApi,
  fantasyAdminCreateSeason,
  fantasyAdminSetSeasonStatus,
  fantasyAdminCreateGameweek,
  fantasyAdminSetGwStatus,
  fantasyAdminLoadFixtures,
  fantasyAdminListChallenges,
  fantasyAdminCreateChallenge,
  fantasyAdminDeleteChallenge,
  fantasyAdminListLeagues,
  fantasyAdminListTeams,
  fantasyAdminDeleteLeague,
  fantasyAdminDeleteTeam,
  fantasyAdminSearchPlayers,
  fantasyAdminUpdatePlayer,
  fantasyAdminGetRules,
  fantasyAdminPutRules,
  fantasyRunPointsSync,
} from "../../services/fantasy";
import {
  useFantasyComps,
  useScoringRules,
  useSyncFantasyPlayers,
} from "../../hooks/fantasy";
import Button from "../../ui/Button";
import { LuRefreshCw, LuPlus, LuPlay } from "react-icons/lu";

const inputCls =
  "rounded-lg fa-input px-3 py-2 text-sm w-full";

const Section = ({ title, children }) => (
  <div className="rounded-2xl bg-emerald-950/60 border border-emerald-900/60 p-5">
    <h3 className="font-bold text-gray-100 mb-4">{title}</h3>
    {children}
  </div>
);

const FantasyAdmin = () => {
  const { data: comps, refetch: refetchComps } = useFantasyComps();
  const { data: rules, refetch: refetchRules } = useScoringRules();
  const syncPlayers = useSyncFantasyPlayers();

  const [counts, setCounts] = useState({});
  const [newSeason, setNewSeason] = useState({ compId: "", apiSeason: "", name: "" });
  const [newGw, setNewGw] = useState({ seasonId: "", number: "", deadline: "" });
  const [rulesText, setRulesText] = useState(null);
  const [syncing, setSyncing] = useState(false);
  const [challenges, setChallenges] = useState([]);
  const [newChallenge, setNewChallenge] = useState({ title: "", description: "", reward: "", endsAt: "" });
  const [manage, setManage] = useState({ leagues: [], teams: [], loaded: false });
  const [playerQuery, setPlayerQuery] = useState("");
  const [playerResults, setPlayerResults] = useState([]);

  const loadChallenges = async () => {
    setChallenges(await fantasyAdminListChallenges());
  };
  // eslint-disable-next-line react-hooks/set-state-in-effect
  React.useEffect(() => { loadChallenges(); }, []);

  const createChallenge = async () => {
    if (!newChallenge.title.trim()) return toast.error("Titre requis");
    const season = seasons[0];
    try {
      await fantasyAdminCreateChallenge({
        seasonId: season?.id ?? null,
        title: newChallenge.title.trim(),
        description: newChallenge.description || null,
        reward: newChallenge.reward || null,
        endsAt: newChallenge.endsAt || null,
      });
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success("Défi créé");
    setNewChallenge({ title: "", description: "", reward: "", endsAt: "" });
    loadChallenges();
  };

  const deleteChallenge = async id => {
    try {
      await fantasyAdminDeleteChallenge(id);
    } catch (e) {
      return toast.error(e.message);
    }
    loadChallenges();
  };

  // ---------- Moderation ----------

  const loadManage = async () => {
    const [leagues, teams] = await Promise.all([
      fantasyAdminListLeagues(),
      fantasyAdminListTeams(),
    ]);
    setManage({ leagues, teams, loaded: true });
  };

  const deleteLeague = async l => {
    if (!window.confirm(`Supprimer la ligue « ${l.name} » ? Membres et matchs H2H seront aussi supprimés.`)) return;
    try {
      await fantasyAdminDeleteLeague(l.id);
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success("Ligue supprimée");
    loadManage();
  };

  const deleteTeam = async t => {
    if (!window.confirm(`Supprimer l'équipe « ${t.name} » ? Effectif, compositions, points et transferts seront aussi supprimés.`)) return;
    try {
      await fantasyAdminDeleteTeam(t.id);
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success("Équipe supprimée");
    loadManage();
    loadCounts();
  };

  const searchPlayersAdmin = async q => {
    setPlayerResults(await fantasyAdminSearchPlayers(q));
  };

  const updatePlayer = async (id, patch) => {
    try {
      await fantasyAdminUpdatePlayer(id, patch);
    } catch (e) {
      return toast.error(e.message);
    }
    setPlayerResults(rs => rs.map(r => (r.id === id ? { ...r, ...patch } : r)));
  };

  const seasons = useMemo(
    () =>
      (comps ?? []).flatMap(c =>
        (c.fantasy_seasons ?? []).map(s => ({ ...s, comp: c })),
      ),
    [comps],
  );

  const loadCounts = async () => {
    setCounts(await loadCountsApi());
  };
  React.useEffect(() => { loadCounts(); }, []);

  const createSeason = async () => {
    if (!newSeason.compId || !newSeason.apiSeason || !newSeason.name) {
      return toast.error("Compétition, saison API et nom requis");
    }
    try {
      await fantasyAdminCreateSeason({
        compId: Number(newSeason.compId),
        apiSeason: Number(newSeason.apiSeason),
        name: newSeason.name,
      });
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success("Saison créée");
    setNewSeason({ compId: "", apiSeason: "", name: "" });
    refetchComps();
  };

  const setSeasonStatus = async (id, status) => {
    try {
      await fantasyAdminSetSeasonStatus(id, status);
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success(`Saison → ${status}`);
    refetchComps();
  };

  const createGw = async () => {
    if (!newGw.seasonId || !newGw.number || !newGw.deadline) {
      return toast.error("Saison, numéro et deadline requis");
    }
    try {
      await fantasyAdminCreateGameweek({
        seasonId: Number(newGw.seasonId),
        number: Number(newGw.number),
        deadline: new Date(newGw.deadline).toISOString(),
      });
    } catch (e) {
      return toast.error(e.message);
    }
    toast.success("Gameweek créée");
    setNewGw({ seasonId: "", number: "", deadline: "" });
    refetchComps();
  };

  const setGwStatus = async (id, status) => {
    try {
      await fantasyAdminSetGwStatus(id, status);
    } catch (e) {
      return toast.error(e.message);
    }
    refetchComps();
  };

  const loadFixtures = async (gw) => {
    try {
      const res = await fantasyAdminLoadFixtures(gw.id);
      toast.success(`${res?.count ?? 0} fixtures associées`);
      refetchComps();
    } catch (e) {
      toast.error(e.message);
    }
  };

  const runPlayerSync = async comp => {
    const season = (comp.fantasy_seasons ?? []).sort((a, b) => b.api_season - a.api_season)[0];
    if (!season) return toast.error("Créez d'abord une saison");
    try {
      const n = await syncPlayers.mutateAsync({
        compApiLeagueId: comp.api_league_id,
        apiSeason: season.api_season,
      });
      toast.success(`${n} joueurs synchronisés`);
      loadCounts();
    } catch (e) {
      toast.error(e.message);
    }
  };

  const runPointsSync = async () => {
    setSyncing(true);
    try {
      await fantasyRunPointsSync();
      toast.success("Sync des points lancée");
    } catch (e) {
      toast.error(e.message);
    } finally {
      setSyncing(false);
    }
  };

  const loadRulesText = async () => {
    try {
      setRulesText(JSON.stringify(await fantasyAdminGetRules(), null, 2));
    } catch (e) {
      toast.error(e.message);
    }
  };
  // eslint-disable-next-line react-hooks/set-state-in-effect
  React.useEffect(() => { if (rules == null) loadRulesText(); }, [rules]);

  const saveRules = async () => {
    try {
      const parsed = JSON.parse(rulesText ?? JSON.stringify(rules ?? {}));
      await fantasyAdminPutRules(parsed);
      toast.success("Règles enregistrées");
      setRulesText(null);
      refetchRules();
    } catch (e) {
      toast.error(`JSON invalide: ${e.message}`);
    }
  };

  return (
    <div className="space-y-5 max-w-5xl">
      {/* Overview */}
      <div className="grid grid-cols-2 md:grid-cols-4 gap-3">
        {Object.entries({
          "Équipes": counts.fantasy_teams,
          "Joueurs": counts.fantasy_players,
          "Gameweeks": counts.fantasy_gameweeks,
          "Transferts": counts.fantasy_transfers,
        }).map(([l, v]) => (
          <div key={l} className="rounded-2xl bg-emerald-950/60 border border-emerald-900/60 p-4">
            <p className="text-2xl font-bold text-gray-100">{v ?? "—"}</p>
            <p className="text-xs text-gray-400 font-bold uppercase">{l}</p>
          </div>
        ))}
      </div>

      <div className="flex gap-2">
        <Button name="Synchroniser les points" type="primary" icon={<LuPlay />}
          onClick={runPointsSync} />
        <Button name="Actualiser" type="simple" icon={<LuRefreshCw />}
          onClick={() => { loadCounts(); refetchComps(); }} />
      </div>

      {/* Competitions & players */}
      <Section title="Compétitions & joueurs">
        <div className="space-y-4">
          {(comps ?? []).map(comp => (
            <div key={comp.id} className="border border-white/10 rounded-xl p-4">
              <div className="flex flex-wrap items-center justify-between gap-2 mb-3">
                <p className="font-bold text-gray-100">{comp.name}</p>
                <Button name="Sync joueurs" type="simple" icon={<LuRefreshCw />}
                  onClick={() => runPlayerSync(comp)} />
              </div>
              <div className="space-y-2">
                {(comp.fantasy_seasons ?? []).map(s => (
                  <div key={s.id} className="flex flex-wrap items-center gap-2 text-sm">
                    <span className="font-semibold text-gray-200">{s.name}</span>
                    <span className="text-xs text-gray-400">API {s.api_season}</span>
                    <select
                      value={s.status}
                      onChange={e => setSeasonStatus(s.id, e.target.value)}
                      className="rounded-lg fa-input px-2 py-1 text-xs"
                    >
                      {["draft", "active", "completed", "archived"].map(st => (
                        <option key={st} value={st}>{st}</option>
                      ))}
                    </select>
                    <span className="text-xs text-gray-400 ml-auto">
                      {(s.fantasy_gameweeks ?? []).length} GW
                    </span>
                  </div>
                ))}
                {!comp.fantasy_seasons?.length && (
                  <p className="text-xs text-gray-400">Aucune saison — créez-en une ci-dessous.</p>
                )}
                {(s => s)(comp.fantasy_seasons?.[0]) && null}
              </div>
            </div>
          ))}
        </div>

        {/* New season */}
        <div className="mt-5 pt-4 border-t border-white/10 grid sm:grid-cols-4 gap-2 items-end">
          <select className={inputCls} value={newSeason.compId}
            onChange={e => setNewSeason(v => ({ ...v, compId: e.target.value }))}>
            <option value="">Compétition…</option>
            {(comps ?? []).map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
          <input className={inputCls} placeholder="Saison API (ex: 2025)" type="number"
            value={newSeason.apiSeason}
            onChange={e => setNewSeason(v => ({ ...v, apiSeason: e.target.value }))} />
          <input className={inputCls} placeholder="Nom (ex: 2025/2026)"
            value={newSeason.name}
            onChange={e => setNewSeason(v => ({ ...v, name: e.target.value }))} />
          <Button name="Créer saison" type="secondary" icon={<LuPlus />}
            onClick={createSeason} />
        </div>
      </Section>

      {/* Gameweeks */}
      <Section title="Gameweeks">
        <div className="grid sm:grid-cols-4 gap-2 items-end mb-4">
          <select className={inputCls} value={newGw.seasonId}
            onChange={e => setNewGw(v => ({ ...v, seasonId: e.target.value }))}>
            <option value="">Saison…</option>
            {seasons.map(s => (
              <option key={s.id} value={s.id}>{s.comp?.name} {s.name}</option>
            ))}
          </select>
          <input className={inputCls} placeholder="N°" type="number"
            value={newGw.number}
            onChange={e => setNewGw(v => ({ ...v, number: e.target.value }))} />
          <input className={inputCls} type="datetime-local"
            value={newGw.deadline}
            onChange={e => setNewGw(v => ({ ...v, deadline: e.target.value }))} />
          <Button name="Créer GW" type="secondary" icon={<LuPlus />}
            onClick={createGw} />
        </div>
        <div className="space-y-4 max-h-[400px] overflow-y-auto">
          {seasons.map(s => (
            <div key={s.id}>
              <p className="text-xs font-bold uppercase text-gray-400 mb-2">
                {s.comp?.name} {s.name}
              </p>
              {(s.fantasy_gameweeks ?? []).map(gw => (
                <div key={gw.id} className="flex flex-wrap items-center gap-2 text-sm py-1.5 border-b border-white/5">
                  <span className="font-bold text-gray-200">GW{gw.number}</span>
                  <span className="text-xs text-gray-400">
                    {gw.deadline ? new Date(gw.deadline).toLocaleString("fr-FR") : ""}
                  </span>
                  <span className="text-xs text-gray-400">
                    {(gw.fixture_ids ?? []).length} fixtures
                  </span>
                  <select
                    value={gw.status}
                    onChange={e => setGwStatus(gw.id, e.target.value)}
                    className="rounded-lg fa-input px-2 py-1 text-xs"
                  >
                    {["upcoming", "open", "deadline_passed", "live", "processing", "completed"].map(st => (
                      <option key={st} value={st}>{st}</option>
                    ))}
                  </select>
                  <button
                    onClick={() => loadFixtures(gw)}
                    className="text-xs font-bold text-emerald-600 hover:underline"
                  >
                    Charger fixtures
                  </button>
                </div>
              ))}
            </div>
          ))}
        </div>
      </Section>

      {/* Challenges */}
      <Section title="Défis">
        <div className="grid sm:grid-cols-4 gap-2 items-end mb-4">
          <input className={`${inputCls} sm:col-span-2`} placeholder="Titre du défi"
            value={newChallenge.title}
            onChange={e => setNewChallenge(v => ({ ...v, title: e.target.value }))} />
          <input className={inputCls} placeholder="Récompense"
            value={newChallenge.reward}
            onChange={e => setNewChallenge(v => ({ ...v, reward: e.target.value }))} />
          <input className={inputCls} type="datetime-local"
            value={newChallenge.endsAt}
            onChange={e => setNewChallenge(v => ({ ...v, endsAt: e.target.value }))} />
        </div>
        <input className={`${inputCls} mb-3`} placeholder="Description"
          value={newChallenge.description}
          onChange={e => setNewChallenge(v => ({ ...v, description: e.target.value }))} />
        <Button name="Créer le défi" type="secondary" icon={<LuPlus />}
          onClick={createChallenge} />
        <div className="mt-4 space-y-2">
          {challenges.map(c => (
            <div key={c.id} className="flex items-center gap-3 text-sm border-b border-white/5 pb-2">
              <div className="flex-1">
                <p className="font-bold text-gray-200">{c.title}</p>
                {c.reward && <p className="text-xs text-amber-600">🏆 {c.reward}</p>}
              </div>
              <button onClick={() => deleteChallenge(c.id)}
                className="text-xs font-bold text-red-500 hover:underline">
                Supprimer
              </button>
            </div>
          ))}
          {!challenges.length && (
            <p className="text-xs text-gray-400">Aucun défi.</p>
          )}
        </div>
      </Section>

      {/* Scoring rules */}
      <Section title="Règles de scoring">
        <textarea
          className={`${inputCls} font-mono text-xs h-64`}
          value={rulesText ?? JSON.stringify(rules ?? {}, null, 2)}
          onChange={e => setRulesText(e.target.value)}
        />
        <div className="mt-3 flex gap-2">
          <Button name="Enregistrer" type="primary" onClick={saveRules} />
          {rulesText != null && (
            <Button name="Annuler" type="simple"
              onClick={() => setRulesText(null)} />
          )}
        </div>
      </Section>

      {/* Moderation */}
      <Section title="Gestion & modération">
        <div className="mb-4">
          <Button
            name={manage.loaded ? "Recharger" : "Charger les données"}
            type="secondary" icon={<LuRefreshCw />}
            onClick={loadManage} />
        </div>

        {manage.loaded && (
          <div className="grid lg:grid-cols-2 gap-5">
            {/* Leagues */}
            <div>
              <p className="text-xs font-bold text-gray-400 mb-2">Ligues ({manage.leagues.length})</p>
              <div className="space-y-1.5 max-h-72 overflow-y-auto">
                {manage.leagues.map(l => (
                  <div key={l.id} className="flex items-center gap-2 text-sm bg-white/5 rounded-lg px-3 py-2">
                    <div className="flex-1 min-w-0">
                      <p className="font-bold text-gray-100 truncate">{l.name}</p>
                      <p className="text-[11px] text-gray-400 truncate">
                        {l.type} · {l.fantasy_seasons?.fantasy_comps?.name} {l.fantasy_seasons?.name}
                      </p>
                    </div>
                    <button onClick={() => deleteLeague(l)}
                      className="text-xs font-bold text-red-400 hover:text-red-300 shrink-0">
                      Supprimer
                    </button>
                  </div>
                ))}
                {!manage.leagues.length && <p className="text-xs text-gray-400">Aucune ligue.</p>}
              </div>
            </div>

            {/* Teams */}
            <div>
              <p className="text-xs font-bold text-gray-400 mb-2">Équipes ({manage.teams.length})</p>
              <div className="space-y-1.5 max-h-72 overflow-y-auto">
                {manage.teams.map(t => (
                  <div key={t.id} className="flex items-center gap-2 text-sm bg-white/5 rounded-lg px-3 py-2">
                    <div className="flex-1 min-w-0">
                      <p className="font-bold text-gray-100 truncate">{t.name}</p>
                      <p className="text-[11px] text-gray-400 truncate">
                        {t.fantasy_seasons?.fantasy_comps?.name} {t.fantasy_seasons?.name} · {t.total_points ?? 0} pts · #{t.user_id?.slice(0, 8)}
                      </p>
                    </div>
                    <button onClick={() => deleteTeam(t)}
                      className="text-xs font-bold text-red-400 hover:text-red-300 shrink-0">
                      Supprimer
                    </button>
                  </div>
                ))}
                {!manage.teams.length && <p className="text-xs text-gray-400">Aucune équipe.</p>}
              </div>
            </div>
          </div>
        )}

        {/* Players */}
        <div className="mt-6 pt-4 border-t border-white/10">
          <p className="text-xs font-bold text-gray-400 mb-2">Joueurs — prix & activation</p>
          <input
            className={`${inputCls} mb-3`}
            placeholder="Rechercher un joueur…"
            value={playerQuery}
            onChange={e => { setPlayerQuery(e.target.value); searchPlayersAdmin(e.target.value); }}
          />
          <div className="space-y-1.5 max-h-72 overflow-y-auto">
            {playerResults.map(p => (
              <div key={p.id} className="flex items-center gap-2 text-sm bg-white/5 rounded-lg px-3 py-2">
                <div className="flex-1 min-w-0">
                  <p className="font-bold text-gray-100 truncate">
                    {p.name} {!p.enabled && <span className="text-[10px] text-red-400">(désactivé)</span>}
                  </p>
                  <p className="text-[11px] text-gray-400">{p.position} · {p.club_name}</p>
                </div>
                <input
                  type="number" step="0.5" min="0"
                  defaultValue={p.price}
                  className="w-20 rounded-lg fa-input px-2 py-1 text-xs"
                  onBlur={e => {
                    const v = Number(e.target.value);
                    if (v !== Number(p.price)) updatePlayer(p.id, { price: v });
                  }}
                />
                <button
                  onClick={() => updatePlayer(p.id, { enabled: !p.enabled })}
                  className={`px-2.5 py-1 rounded-lg text-xs font-bold ${p.enabled ? "bg-emerald-500/15 text-emerald-300" : "bg-white/10 text-gray-400"}`}
                >
                  {p.enabled ? "Actif" : "Inactif"}
                </button>
              </div>
            ))}
            {playerQuery.trim() && !playerResults.length && (
              <p className="text-xs text-gray-400">Aucun joueur trouvé.</p>
            )}
          </div>
        </div>
      </Section>
    </div>
  );
};

export default FantasyAdmin;
