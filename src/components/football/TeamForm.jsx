import React from "react";
import { Link } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { useTeamFormFixtures, useStandings } from "../../hooks/football";
import TeamLogo from "./TeamLogo";
import Spinner from "../../ui/Spinner";
import EmptyState from "./EmptyState";
import { LuTrophy, LuHouse, LuPlane } from "react-icons/lu";

// ---------- helpers ----------

const EUROPEAN_RE =
  /champions league|europa league|conference league|world cup|coupe du monde|euro|eurocopa|copa america|africa cup|asian cup|club world cup/i;

const isEuropean = f =>
  f.league?.country === "World" || EUROPEAN_RE.test(f.league?.name ?? "");

const isCup = f =>
  !isEuropean(f) &&
  /cup|coupe|copa|pokal|trophy|super/i.test(f.league?.name ?? "");

const compPass = (f, filter, leagueId) => {
  if (filter === "league") return f.league?.id === leagueId;
  if (filter === "cup") return isCup(f);
  if (filter === "europe") return isEuropean(f);
  return true; // "all"
};

/** Turn raw fixtures into per-team results for completed matches only. */
const buildResults = (fixtures, teamId) =>
  (fixtures ?? [])
    .filter(f => f.status?.isFinished && f.goals?.home != null && f.goals?.away != null)
    .map(f => {
      const isHome = f.homeTeam?.id === teamId;
      const gf = isHome ? f.goals.home : f.goals.away;
      const ga = isHome ? f.goals.away : f.goals.home;
      const res = gf > ga ? "W" : gf < ga ? "L" : "D";
      const opponent = isHome ? f.awayTeam : f.homeTeam;
      return { f, isHome, gf, ga, res, opponent };
    })
    .sort((a, b) => (b.f.timestamp ?? 0) - (a.f.timestamp ?? 0));

const emptyStats = () => ({
  played: 0, win: 0, draw: 0, lose: 0, gf: 0, ga: 0, gd: 0, cs: 0,
});

const summarize = results => {
  const s = emptyStats();
  for (const r of results) {
    s.played += 1;
    s.gf += r.gf;
    s.ga += r.ga;
    if (r.ga === 0) s.cs += 1;
    if (r.res === "W") s.win += 1;
    else if (r.res === "D") s.draw += 1;
    else s.lose += 1;
  }
  s.gd = s.gf - s.ga;
  return s;
};

/** Winning/unbeaten streak text from most recent results backwards. */
const streakText = results => {
  if (!results.length) return "—";
  const last = results[0].res;
  let n = 0;
  for (const r of results) {
    if (r.res !== last) break;
    n += 1;
  }
  if (last === "W") return n > 1 ? `${n} ${"victoires"}` : "1 victoire";
  // unbeaten run (W/D only) from the top
  let unbeaten = 0;
  for (const r of results) {
    if (r.res === "L") break;
    unbeaten += 1;
  }
  if (unbeaten === results.length || unbeaten > 1) return "Invaincu";
  return last === "D" ? "1 match nul" : "1 défaite";
};

const avg = (num, den) => (den ? (num / den).toFixed(1) : "—");

// ---------- UI atoms ----------

const ResultDot = ({ r }) => {
  const { t } = useTranslation();
  const colors = {
    W: "bg-emerald-500 text-white hover:bg-emerald-400",
    D: "bg-gray-500 text-white hover:bg-gray-400",
    L: "bg-red-500 text-white hover:bg-red-400",
  };
  const label = { W: t("Victoire"), D: t("Nul"), L: t("Défaite") }[r.res];
  return (
    <Link
      to={`/match/${r.f.id}`}
      title={`${r.opponent?.name ?? ""} ${r.gf}-${r.ga} · ${label}`}
      className={`inline-flex items-center justify-center w-6 h-6 rounded-md text-[0.65rem] font-black transition-colors ${colors[r.res]}`}
    >
      {r.res}
    </Link>
  );
};

const FormStrip = ({ results, count }) => {
  const { t } = useTranslation();
  const shown = results.slice(0, count);
  if (!shown.length)
    return <p className="text-gray-500 text-xs py-2">{t("Aucun match terminé.")}</p>;
  return (
    <div className="flex flex-wrap items-center gap-1">
      {shown.map((r, i) => (
        <ResultDot key={r.f.id ?? i} r={r} />
      ))}
    </div>
  );
};

const StatLine = ({ label, value }) => (
  <div className="flex justify-between text-xs py-1 border-b border-emerald-900/40 last:border-0">
    <span className="text-gray-400">{label}</span>
    <span className="font-semibold text-gray-100 tabular-nums">{value}</span>
  </div>
);

const SummaryBlock = ({ title, icon, stats, results }) => {
  const { t } = useTranslation();
  if (!stats.played)
    return (
      <div>
        <p className="text-[0.65rem] font-bold uppercase tracking-wider text-gray-500 mb-2 flex items-center gap-1">
          {icon} {title}
        </p>
        <p className="text-gray-500 text-xs">{t("Aucune donnée")}</p>
      </div>
    );
  return (
    <div>
      <p className="text-[0.65rem] font-bold uppercase tracking-wider text-gray-500 mb-2 flex items-center gap-1">
        {icon} {title}
      </p>
      <FormStrip results={results} count={10} />
      <div className="mt-2">
        <StatLine label={t("Matchs joués")} value={stats.played} />
        <StatLine label={t("V / N / D")} value={`${stats.win} / ${stats.draw} / ${stats.lose}`} />
        <StatLine label={t("Buts marqués")} value={stats.gf} />
        <StatLine label={t("Buts encaissés")} value={stats.ga} />
        <StatLine label={t("Différence")} value={stats.gd > 0 ? `+${stats.gd}` : stats.gd} />
        <StatLine label={t("Clean sheets")} value={stats.cs} />
        <StatLine label={t("Moy. buts marqués")} value={avg(stats.gf, stats.played)} />
        <StatLine label={t("Moy. buts encaissés")} value={avg(stats.ga, stats.played)} />
        <StatLine label={t("Série en cours")} value={streakText(results)} />
      </div>
    </div>
  );
};

const TeamColumn = ({ team, results, stats, venueStats, awayStatsSplit, standing, count }) => {
  const { t } = useTranslation();
  return (
    <div className="bg-emerald-900/20 border border-emerald-900/50 rounded-xl p-4">
      <div className="flex items-center gap-2.5 mb-3">
        <TeamLogo logo={team.logo} name={team.name} size="w-8 h-8" />
        <div className="min-w-0">
          <Link to={`/equipes/${team.id}`} className="font-bold text-sm text-gray-100 hover:text-emerald-300 truncate block">
            {team.name}
          </Link>
          {standing && (
            <span className="text-[0.65rem] text-emerald-400 font-semibold">
              {t("Position")} {standing.rank} · {standing.points} {t("pts")}
            </span>
          )}
        </div>
      </div>

      <p className="text-[0.65rem] font-bold uppercase tracking-wider text-gray-500 mb-1.5">
        {t("Résultats récents")}
      </p>
      <FormStrip results={results} count={count} />
      <div className="mt-2.5">
        <StatLine label={t("Matchs joués")} value={stats.played} />
        <StatLine label={t("V / N / D")} value={`${stats.win} / ${stats.draw} / ${stats.lose}`} />
        <StatLine label={t("Buts")} value={`${stats.gf} : ${stats.ga}`} />
        <StatLine label={t("Différence")} value={stats.gd > 0 ? `+${stats.gd}` : stats.gd} />
        <StatLine label={t("Clean sheets")} value={stats.cs} />
        <StatLine label={t("Moy. marqués / encaissés")} value={`${avg(stats.gf, stats.played)} / ${avg(stats.ga, stats.played)}`} />
        <StatLine label={t("Série")} value={streakText(results)} />
      </div>

      <div className="grid grid-cols-2 gap-3 mt-4">
        <div>
          <p className="text-[0.6rem] font-bold uppercase tracking-wider text-emerald-400/80 mb-1.5 flex items-center gap-1">
            <LuHouse className="text-[0.7rem]" /> {t("Domicile")}
          </p>
          <StatLine label={t("Joués")} value={venueStats.played} />
          <StatLine label={t("V / N / D")} value={`${venueStats.win} / ${venueStats.draw} / ${venueStats.lose}`} />
          <StatLine label={t("Buts")} value={`${venueStats.gf} : ${venueStats.ga}`} />
        </div>
        <div>
          <p className="text-[0.6rem] font-bold uppercase tracking-wider text-sky-400/80 mb-1.5 flex items-center gap-1">
            <LuPlane className="text-[0.7rem]" /> {t("Extérieur")}
          </p>
          <StatLine label={t("Joués")} value={awayStatsSplit.played} />
          <StatLine label={t("V / N / D")} value={`${awayStatsSplit.win} / ${awayStatsSplit.draw} / ${awayStatsSplit.lose}`} />
          <StatLine label={t("Buts")} value={`${awayStatsSplit.gf} : ${awayStatsSplit.ga}`} />
        </div>
      </div>
    </div>
  );
};

const CmpRow = ({ label, hv, av }) => (
  <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-2 py-1.5 border-b border-emerald-900/40 last:border-0 text-xs">
    <span className="font-bold text-gray-100 tabular-nums text-right">{hv}</span>
    <span className="text-gray-500 text-center text-[0.65rem] uppercase tracking-wide">{label}</span>
    <span className="font-bold text-gray-100 tabular-nums">{av}</span>
  </div>
);

// ---------- main component ----------

const TeamForm = ({ match }) => {
  const { t } = useTranslation();
  const home = match.homeTeam;
  const away = match.awayTeam;
  const leagueId = match.league?.id;
  const season = match.league?.season;

  const { data: homeFixtures = [], isLoading: hLoading } = useTeamFormFixtures({
    team: home?.id,
    season,
  });
  const { data: awayFixtures = [], isLoading: aLoading } = useTeamFormFixtures({
    team: away?.id,
    season,
  });
  const { data: standingsGroups = [] } = useStandings({
    league: leagueId,
    season,
  });

  const [comp, setComp] = React.useState("all");
  const [window_, setWindow] = React.useState(10);

  const allHome = React.useMemo(() => buildResults(homeFixtures, home?.id), [homeFixtures, home?.id]);
  const allAway = React.useMemo(() => buildResults(awayFixtures, away?.id), [awayFixtures, away?.id]);

  const filtered = (all) =>
    all.filter(r => compPass(r.f, comp, leagueId)).slice(0, window_);

  const homeRes = filtered(allHome);
  const awayRes = filtered(allAway);

  const homeStats = summarize(homeRes);
  const awayStats = summarize(awayRes);
  const homeVenue = summarize(homeRes.filter(r => r.isHome));
  const homeAway = summarize(homeRes.filter(r => !r.isHome));
  const awayVenue = summarize(awayRes.filter(r => r.isHome));
  const awayAway = summarize(awayRes.filter(r => !r.isHome));

  // Comparison uses the unfiltered last-5 of each team (spec: "Last 5 wins")
  const homeLast5 = allHome.slice(0, 5);
  const awayLast5 = allAway.slice(0, 5);
  const homeAll10 = summarize(allHome.slice(0, 10));
  const awayAll10 = summarize(allAway.slice(0, 10));

  const compFilters = [
    ["all", t("Toutes compétitions")],
    ["league", t("Championnat actuel")],
    ["cup", t("Coupes nationales")],
    ["europe", t("Compétitions européennes")],
  ];

  const findStanding = teamId => {
    for (const g of standingsGroups ?? []) {
      const row = (g.rows ?? []).find(r => r.team?.id === teamId);
      if (row) return row;
    }
    return null;
  };
  const homeStanding = findStanding(home?.id);
  const awayStanding = findStanding(away?.id);

  if (hLoading || aLoading) return <Spinner />;

  const hasAny = allHome.length || allAway.length;
  if (!hasAny)
    return (
      <EmptyState
        title={t("Forme indisponible")}
        message={t("Pas assez de données historiques pour calculer la forme de ces équipes.")}
        icon={<LuTrophy />}
      />
    );

  const chip = (active, onClick, children) => (
    <button
      key={children}
      onClick={onClick}
      className={`px-3 py-1 text-[0.7rem] font-semibold whitespace-nowrap rounded-full transition-colors cursor-pointer ${
        active
          ? "bg-emerald-500 text-white"
          : "fa-tab-inactive bg-emerald-500/10 text-emerald-700 hover:bg-emerald-500/20"
      }`}
    >
      {children}
    </button>
  );

  return (
    <div className="space-y-5">
      {/* competition + window filters */}
      <div className="flex flex-wrap items-center gap-1.5">
        {compFilters.map(([id, label]) => chip(comp === id, () => setComp(id), label))}
        <span className="w-px h-4 bg-emerald-800 mx-1" />
        {[5, 10].map(n => chip(window_ === n, () => setWindow(n), `${n} derniers`))}
      </div>

      {/* recent form per team */}
      <div className="grid md:grid-cols-2 gap-4">
        <TeamColumn
          team={home}
          results={homeRes}
          stats={homeStats}
          venueStats={homeVenue}
          awayStatsSplit={homeAway}
          standing={homeStanding}
          count={window_}
        />
        <TeamColumn
          team={away}
          results={awayRes}
          stats={awayStats}
          venueStats={awayVenue}
          awayStatsSplit={awayAway}
          standing={awayStanding}
          count={window_}
        />
      </div>

      {/* league position detail */}
      {(homeStanding || awayStanding) && (
        <div className="bg-emerald-900/20 border border-emerald-900/50 rounded-xl p-4">
          <p className="text-[0.65rem] font-bold uppercase tracking-wider text-gray-500 mb-3">
            {t("Championnat — saison en cours")}
          </p>
          <div className="grid sm:grid-cols-2 gap-4">
            {[home, away].map((team, i) => {
              const st = i === 0 ? homeStanding : awayStanding;
              if (!st) return null;
              return (
                <div key={team.id} className="flex items-center gap-3">
                  <TeamLogo logo={team.logo} name={team.name} size="w-7 h-7" />
                  <div className="text-xs space-y-0.5">
                    <p className="font-bold text-gray-100">{team.name}</p>
                    <p className="text-gray-400 tabular-nums">
                      {t("Pos.")} {st.rank} · {st.points} {t("pts")} · {st.played} {t("MJ")} ·{" "}
                      {st.win}V {st.draw}N {st.lose}D · {t("Diff.")} {st.goalsDiff > 0 ? `+${st.goalsDiff}` : st.goalsDiff}
                    </p>
                    {st.form && (
                      <p className="text-gray-500">{t("Forme ligue")} : {st.form}</p>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <p className="text-[0.6rem] text-gray-600 mt-2">
            {t("Évolution de position : données historiques non disponibles.")}
          </p>
        </div>
      )}

      {/* form comparison */}
      <div className="bg-emerald-900/20 border border-emerald-900/50 rounded-xl p-4">
        <p className="text-[0.65rem] font-bold uppercase tracking-wider text-gray-500 mb-2">
          {t("Comparaison de forme")}
        </p>
        <CmpRow label={t("Victoires (5 derniers)")} hv={homeLast5.filter(r => r.res === "W").length} av={awayLast5.filter(r => r.res === "W").length} />
        <CmpRow label={t("Matchs nuls (5 derniers)")} hv={homeLast5.filter(r => r.res === "D").length} av={awayLast5.filter(r => r.res === "D").length} />
        <CmpRow label={t("Défaites (5 derniers)")} hv={homeLast5.filter(r => r.res === "L").length} av={awayLast5.filter(r => r.res === "L").length} />
        <CmpRow label={t("Buts marqués (10 derniers)")} hv={homeAll10.gf} av={awayAll10.gf} />
        <CmpRow label={t("Buts encaissés (10 derniers)")} hv={homeAll10.ga} av={awayAll10.ga} />
        <CmpRow label={t("Clean sheets (10 derniers)")} hv={homeAll10.cs} av={awayAll10.cs} />
        <CmpRow label={t("Série en cours")} hv={streakText(allHome)} av={streakText(allAway)} />
      </div>
    </div>
  );
};

export default TeamForm;
