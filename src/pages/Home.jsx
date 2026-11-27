import React from "react";
import { Link } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { Container } from "../ui/Container";
import { usePostData } from "../hooks/usePostData";
import { useCategories } from "../hooks/useCategories";
import {
  useLiveFixtures,
  useFixturesByDate,
  useLeagues,
  useTopScorers,
} from "../hooks/football";
import { FEATURED_LEAGUES } from "../services/football/leagues";
import { todayParam, shiftDays } from "../services/football/endpoints";
import { formatMatchDay, formatDate, localizePost } from "../utils/helpers";
import SectionHeader from "../components/football/SectionHeader";
import MatchList from "../components/football/MatchList";
import { MatchListSkeleton } from "../components/football/Skeleton";
import EmptyState from "../components/football/EmptyState";
import TeamLogo from "../components/football/TeamLogo";
import ScorerRow from "../components/football/ScorerRow";
import ImageDownloadButton from "../components/football/ImageDownloadButton";
import { LuArrowRight, LuZap } from "react-icons/lu";
import { LuTrophy } from "react-icons/lu";
import Spinner from "../ui/Spinner";
import AdBanner from "../components/AdBanner";
import { useSEO } from "../utils/seo";

const categoryName = (post) =>
  post?.Categories?.name ?? post?.Categories?.[0]?.name ?? null;

const NewsCard = ({ post, large = false }) => {
  const { t } = useTranslation();
  const lp = localizePost(post);
  return (
    <Link
      to={`/news/${post.slug}`}
      className={`group block bg-emerald-950/70 border border-emerald-900/60 rounded-2xl overflow-hidden hover:border-emerald-500/50 transition-colors ${
        large ? "md:col-span-2 md:row-span-2" : ""
      }`}
    >
      <div
        className={`w-full ${large ? "aspect-[16/9] md:aspect-[2/1]" : "aspect-[16/9]"} bg-emerald-900/40 bg-cover bg-center`}
        style={{
          backgroundImage: post.featuredImage
            ? `url(${post.featuredImage})`
            : undefined,
        }}
      />
      <div className="p-4">
        <div className="flex items-center gap-3 text-[0.65rem] uppercase tracking-wider text-gray-500 mb-2">
          {categoryName(post) && (
            <span className="text-emerald-400 font-bold">
              {categoryName(post)}
            </span>
          )}
          {post.isBreaking && (
            <span className="flex items-center gap-1 text-emerald-400 font-bold">
              <LuZap /> {t("À la une")}
            </span>
          )}
          <span className="normal-case">{formatDate(post.created_at)}</span>
          <span>{post.readingTime ?? "—"} min</span>
        </div>
        <h3
          className={`font-serif text-gray-50 group-hover:text-emerald-400 transition-colors leading-snug ${
            large ? "text-2xl md:text-3xl" : "text-lg"
          }`}
        >
          {lp.title}
        </h3>
        {!large && lp.excerpt && (
          <p className="text-gray-400 text-sm mt-2 line-clamp-2">
            {lp.excerpt}
          </p>
        )}
      </div>
    </Link>
  );
};

const LiveBigGamesBar = () => {
  const { t } = useTranslation();
  // Big-matchday results strip: Mondays (after the weekend) and
  // Thursdays (after Champions League Tue/Wed fixtures).
  // UTC day — fixture dates are UTC, so this matches the data window.
  const day = new Date().getUTCDay();
  const isMatchday = day === 1 || day === 4;
  const { data: allLive = [] } = useLiveFixtures();
  const today = todayParam();

  const featuredIds = new Set(FEATURED_LEAGUES.map((l) => l.id));
  const live = [...allLive].sort((a, b) => {
    // Featured leagues first, then by kickoff time
    const af = featuredIds.has(a.league?.id) ? 0 : 1;
    const bf = featuredIds.has(b.league?.id) ? 0 : 1;
    return af - bf || new Date(a.date) - new Date(b.date);
  });

  // On matchdays the results marquee takes this slot instead.
  // When fewer than 3 live matches, top up the strip with the latest
  // finished results from the big leagues.
  const needResults = !isMatchday && live.length < 3;
  const d1 = useFixturesByDate(shiftDays(today, -1), needResults);
  const d2 = useFixturesByDate(shiftDays(today, -2), needResults);
  const recentResults = needResults
    ? [d1.data, d2.data]
        .flat()
        .filter((f) => f?.status?.isFinished && featuredIds.has(f.league?.id))
        .sort((a, b) => new Date(b.date) - new Date(a.date))
        .slice(0, 12)
    : [];

  const items = [...live, ...recentResults];
  if (isMatchday || !items.length) return null;

  const reps = Math.max(2, Math.ceil(24 / items.length));
  const loop = Array.from({ length: reps }, () => items).flat();
  const marqueeItems = [...loop, ...loop];

  return (
    <div className="bg-emerald-950/60 border-b border-emerald-900/60 sticky top-20 z-40 backdrop-blur-sm">
      <Container>
        <div className="flex items-center gap-3 py-2 overflow-hidden">
          {live.length ? (
            <span
              className="shrink-0 flex items-center gap-1.5 text-emerald-500"
              title={t("En direct")}
            >
              <span className="relative flex h-2 w-2">
                <span className="animate-ping absolute inline-flex h-full w-full rounded-full bg-emerald-400 opacity-75" />
                <span className="relative inline-flex rounded-full h-2 w-2 bg-emerald-500" />
              </span>
            </span>
          ) : (
            <span
              className="shrink-0 flex items-center text-emerald-500"
              title={t("Grands résultats")}
            >
              <LuTrophy className="text-base" />
            </span>
          )}
          <div className="overflow-hidden flex-1">
            <div
              className="marquee-track marquee-slow flex gap-2"
              onTouchStart={(e) =>
                (e.currentTarget.style.animationPlayState = "paused")
              }
              onTouchEnd={(e) =>
                (e.currentTarget.style.animationPlayState = "")
              }
              onTouchCancel={(e) =>
                (e.currentTarget.style.animationPlayState = "")
              }
            >
              {marqueeItems.map((f, i) => (
                <Link
                  key={`${f.id}-${i}`}
                  to={`/match/${f.id}`}
                  className="shrink-0 flex items-center gap-1.5 sm:gap-2 bg-emerald-900/40 hover:bg-emerald-900/70 rounded-full pl-1.5 sm:pl-2 pr-2.5 sm:pr-3 py-1.5 transition-colors"
                >
                  <TeamLogo
                    logo={f.league.logo}
                    name={f.league.name}
                    size="w-4 h-4"
                  />
                  <TeamLogo
                    logo={f.homeTeam.logo}
                    name={f.homeTeam.name}
                    size="w-4 h-4"
                  />
                  <span className="text-xs text-gray-300 whitespace-nowrap flex items-center">
                    <span className="max-w-[4.5rem] sm:max-w-none truncate">
                      {f.homeTeam.name}
                    </span>
                    <span
                      className={`font-bold tabular-nums mx-1 ${
                        f.status?.isLive ? "text-red-500" : "text-gray-100"
                      }`}
                    >
                      {f.goals.home ?? 0} - {f.goals.away ?? 0}
                    </span>
                    <span className="max-w-[4.5rem] sm:max-w-none truncate">
                      {f.awayTeam.name}
                    </span>
                    {f.status?.isLive && (
                      <span className="ml-1.5 text-[0.65rem] font-bold text-red-400 tabular-nums">
                        {f.status.label}
                      </span>
                    )}
                  </span>
                  <TeamLogo
                    logo={f.awayTeam.logo}
                    name={f.awayTeam.name}
                    size="w-4 h-4"
                  />
                </Link>
              ))}
            </div>
          </div>
        </div>
      </Container>
    </div>
  );
};

const WeekendResultsBar = () => {
  const { t } = useTranslation();
  const today = todayParam();
  // Big-matchday results strip: Mondays (after the weekend) and
  // Thursdays (after Champions League Tue/Wed fixtures).
  // UTC day — fixture dates are UTC, so this matches the data window.
  const day = new Date().getUTCDay();
  const isMatchday = day === 1 || day === 4;
  const d1 = useFixturesByDate(shiftDays(today, -1), isMatchday);
  const d2 = useFixturesByDate(shiftDays(today, -2), isMatchday);
  const d3 = useFixturesByDate(shiftDays(today, -3), isMatchday);

  const featuredIds = new Set(FEATURED_LEAGUES.map((l) => l.id));
  const results = [d1.data, d2.data, d3.data]
    .flat()
    .filter((f) => f?.status?.isFinished && featuredIds.has(f.league?.id))
    .sort((a, b) => new Date(b.date) - new Date(a.date));

  if (!isMatchday || !results.length) return null;

  // The -50% marquee loop needs the track wider than the viewport.
  // Repeat the set enough times (then duplicate for the seamless loop)
  // so it never collapses on small screens with few results.
  const reps = Math.max(2, Math.ceil(24 / results.length));
  const loop = Array.from({ length: reps }, () => results).flat();
  const marqueeItems = [...loop, ...loop];

  return (
    <div className="bg-emerald-950/60 border-b border-emerald-900/60 sticky top-20 z-40 backdrop-blur-sm">
      <Container>
        <div className="flex items-center gap-3 py-2 overflow-hidden">
          <span
            className="shrink-0 flex items-center text-emerald-500"
            title={t("Grands résultats")}
          >
            <LuTrophy className="text-base" />
          </span>
          <div className="overflow-hidden flex-1">
            <div
              className="marquee-track marquee-slow flex gap-2"
              onTouchStart={(e) =>
                (e.currentTarget.style.animationPlayState = "paused")
              }
              onTouchEnd={(e) =>
                (e.currentTarget.style.animationPlayState = "")
              }
              onTouchCancel={(e) =>
                (e.currentTarget.style.animationPlayState = "")
              }
            >
              {marqueeItems.map((f, i) => (
                <Link
                  key={`${f.id}-${i}`}
                  to={`/match/${f.id}`}
                  className="shrink-0 flex items-center gap-1.5 sm:gap-2 bg-emerald-900/40 hover:bg-emerald-900/70 rounded-full pl-1.5 sm:pl-2 pr-2.5 sm:pr-3 py-1.5 transition-colors"
                >
                  <TeamLogo
                    logo={f.league.logo}
                    name={f.league.name}
                    size="w-4 h-4"
                  />
                  <TeamLogo
                    logo={f.homeTeam.logo}
                    name={f.homeTeam.name}
                    size="w-4 h-4"
                  />
                  <span className="text-xs text-gray-300 whitespace-nowrap flex items-center">
                    <span className="max-w-[4.5rem] sm:max-w-none truncate">
                      {f.homeTeam.name}
                    </span>
                    <span className="font-bold text-gray-100 tabular-nums mx-1">
                      {f.goals.home ?? 0} - {f.goals.away ?? 0}
                    </span>
                    <span className="max-w-[4.5rem] sm:max-w-none truncate">
                      {f.awayTeam.name}
                    </span>
                  </span>
                  <TeamLogo
                    logo={f.awayTeam.logo}
                    name={f.awayTeam.name}
                    size="w-4 h-4"
                  />
                </Link>
              ))}
            </div>
          </div>
        </div>
      </Container>
    </div>
  );
};

const Home = () => {
  const { t } = useTranslation();
  useSEO({
    title: "Football Autopsie — Football, News & Scores en direct",
    description:
      "Football Autopsie : actualités football, matchs en direct, scores, classements, équipes et joueurs des grands championnats.",
    path: "/",
  });
  const scorerCardRefs = React.useRef({});
  const { data: posts = [], isLoading: postsLoading } = usePostData();
  const { data: allLive = [], isLoading: liveLoading } = useLiveFixtures();
  const today = todayParam();
  const { data: allToday = [], isLoading: todayLoading } =
    useFixturesByDate(today);

  // Home only surfaces the top competitions, not every fixture worldwide
  const featuredIds = new Set(FEATURED_LEAGUES.map((l) => l.id));
  const todayFixtures = allToday.filter((f) => featuredIds.has(f.league?.id));
  // Live matches are shown regardless of competition — the list is small
  const live = allLive;

  const { data: allLeagues = [] } = useLeagues();
  const leagueById = Object.fromEntries(allLeagues.map((l) => [l.id, l]));
  const featuredLeagues = FEATURED_LEAGUES.map((f) => leagueById[f.id]).filter(
    Boolean,
  );
  const scorerLeagues = [39, 140, 61]; // PL, La Liga, Ligue 1
  const scorersQueries = [
    useTopScorers({ league: 39 }),
    useTopScorers({ league: 140 }),
    useTopScorers({ league: 61 }),
  ];

  const published = posts ?? [];
  const [featured] = published;
  const latest = published.slice(1, 3);
  const { data: categories = [] } = useCategories();
  const [activeCategory, setActiveCategory] = React.useState("all");
  const categoryPosts =
    activeCategory === "all"
      ? published
      : published.filter(
          (p) => String(p.categoryId) === String(activeCategory),
        );

  if (postsLoading) return <Spinner />;

  return (
    <div className="pb-16">
      <LiveBigGamesBar />
      <WeekendResultsBar />

      <Container>
        <h1 className="sr-only">
          Football Autopsie — Actualités, scores et statistiques football
        </h1>
        {/* Hero news */}
        <section className="mt-6">
          <SectionHeader
            title={t("Actualités")}
            subtitle={t("Toute l'actualité football")}
            action={
              <Link
                to="/news"
                className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
              >
                {t("Tout voir")} <LuArrowRight />
              </Link>
            }
          />
          {published.length ? (
            <div className="grid grid-cols-1 md:grid-cols-4 gap-4 fa-stagger">
              {featured && <NewsCard post={featured} large />}
              {latest.map((p) => (
                <NewsCard key={p.id} post={p} />
              ))}
            </div>
          ) : (
            <EmptyState
              title={t("Aucun article publié")}
              message={t(
                "Les prochains articles de Football Autopsie apparaîtront ici.",
              )}
            />
          )}
        </section>

        {/* Featured competitions */}
        {featuredLeagues.length > 0 && (
          <section className="mt-10">
            <SectionHeader
              title={t("Compétitions")}
              subtitle={t("Les plus grandes championnats")}
              action={
                <Link
                  to="/ligues"
                  className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
                >
                  {t("Toutes")} <LuArrowRight />
                </Link>
              }
            />
            <div className="overflow-hidden -mx-1 px-1">
              <div className="marquee-track flex gap-3 pb-2">
                {[...featuredLeagues, ...featuredLeagues].map((l, i) => (
                  <Link
                    key={`${l.id}-${i}`}
                    to={`/ligues/${l.id}`}
                    className="shrink-0 flex items-center gap-3 bg-white rounded-2xl px-4 py-3 hover:bg-green-100 transition-colors min-w-52"
                  >
                    <TeamLogo logo={l.logo} name={l.name} size="w-10 h-10" />
                    <div className="min-w-0">
                      <p className="text-sm font-semibold text-black truncate">
                        {l.name}
                      </p>
                      <p className="text-[0.65rem] text-gray-500 truncate">
                        {l.country}
                      </p>
                    </div>
                  </Link>
                ))}
              </div>
            </div>
          </section>
        )}

        <AdBanner variant="leaderboard" className="mt-10" />

        {/* Live + today */}
        <section className="mt-12 grid grid-cols-1 lg:grid-cols-2 gap-6">
          <div>
            <SectionHeader
              title={t("En direct")}
              subtitle={t("Matchs en cours")}
              action={
                <Link
                  to="/scores"
                  className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
                >
                  {t("Scores")} <LuArrowRight />
                </Link>
              }
            />
            {liveLoading ? (
              <MatchListSkeleton rows={3} />
            ) : live.length ? (
              <MatchList fixtures={live} showLeague />
            ) : (
              <EmptyState
                title={t("Aucun match en direct")}
                message={t(
                  "Revenez plus tard pour suivre les matchs en direct.",
                )}
              />
            )}
          </div>
          <div>
            <SectionHeader
              title={t("Aujourd'hui")}
              subtitle={formatMatchDay(new Date(), t)}
              action={
                <Link
                  to="/matchs"
                  className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
                >
                  {t("Tous les matchs")} <LuArrowRight />
                </Link>
              }
            />
            {todayLoading ? (
              <MatchListSkeleton rows={4} />
            ) : todayFixtures.length ? (
              <MatchList fixtures={todayFixtures} showLeague />
            ) : (
              <EmptyState
                title={t("Aucun match aujourd'hui")}
                message={t("Consultez le calendrier complet des matchs.")}
              />
            )}
          </div>
        </section>

        {/* Top scorers */}
        <section className="mt-12">
          <SectionHeader
            title={t("Meilleurs buteurs")}
            subtitle={t("Top buteurs des grands championnats")}
            action={
              <Link
                to="/ligues"
                className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
              >
                {t("Compétitions")} <LuArrowRight />
              </Link>
            }
          />
          <div className="grid grid-cols-1 md:grid-cols-3 gap-4 fa-stagger">
            {scorerLeagues.map((leagueId, i) => {
              const league = leagueById[leagueId];
              const scorers = scorersQueries[i]?.data ?? [];
              return (
                <div
                  key={leagueId}
                  ref={(el) => (scorerCardRefs.current[leagueId] = el)}
                  className="bg-emerald-950/60 border border-emerald-900/60 rounded-2xl overflow-hidden"
                >
                  <div className="flex items-stretch bg-emerald-900/40 border-b border-emerald-900/60">
                    <Link
                      to={`/ligues/${leagueId}`}
                      className="flex items-center gap-2 px-4 py-2.5 flex-1 min-w-0 hover:bg-emerald-900/60 transition-colors"
                    >
                      <TeamLogo
                        logo={league?.logo}
                        name={league?.name ?? ""}
                        size="w-5 h-5"
                      />
                      <span className="text-xs font-bold uppercase tracking-wider text-emerald-100 truncate">
                        {league?.name ?? t("Championnat")}
                      </span>
                    </Link>
                    <div className="flex items-center pr-2">
                      <ImageDownloadButton
                        getNode={() => scorerCardRefs.current[leagueId]}
                        filename={`top-buteurs-${leagueId}`}
                        iconOnly
                        className="!px-2 !py-1 my-1"
                      />
                    </div>
                  </div>
                  {scorers.length ? (
                    scorers
                      .slice(0, 5)
                      .map((e) => (
                        <ScorerRow key={e.player.id} entry={e} metric="goals" />
                      ))
                  ) : (
                    <p className="text-gray-500 text-sm p-4 text-center">
                      {t("Aucune donnée")}
                    </p>
                  )}
                </div>
              );
            })}
          </div>
        </section>

        {/* News by category */}
        <section className="mt-12">
          <SectionHeader
            title={t("News")}
            subtitle={t("Les derniers articles")}
            action={
              <Link
                to="/news"
                className="flex items-center gap-1 text-emerald-600 text-xs font-semibold hover:text-emerald-700"
              >
                {t("Tout voir")} <LuArrowRight />
              </Link>
            }
          />
          {categories.length > 0 && (
            <div className="flex gap-2 overflow-x-auto pb-2 -mx-1 px-1 mb-4">
              <button
                onClick={() => setActiveCategory("all")}
                className={`shrink-0 px-4 py-1.5 rounded-full text-xs font-bold uppercase tracking-wide transition-colors cursor-pointer ${
                  activeCategory === "all"
                    ? "bg-emerald-600 text-white"
                    : "fa-input hover:bg-emerald-500/10"
                }`}
              >
                {t("Toutes")}
              </button>
              {categories.map((c) => (
                <button
                  key={c.id}
                  onClick={() => setActiveCategory(c.id)}
                  className={`shrink-0 px-4 py-1.5 rounded-full text-xs font-bold uppercase tracking-wide transition-colors cursor-pointer ${
                    String(activeCategory) === String(c.id)
                      ? "bg-emerald-600 text-white"
                      : "fa-input hover:bg-emerald-500/10"
                  }`}
                >
                  {c.name}
                </button>
              ))}
            </div>
          )}
          {categoryPosts.length ? (
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4 fa-stagger">
              {categoryPosts.slice(0, 8).map((p) => (
                <NewsCard key={p.id} post={p} />
              ))}
            </div>
          ) : (
            <EmptyState title={t("Aucun article dans cette catégorie")} />
          )}
        </section>
      </Container>
    </div>
  );
};

export default Home;
