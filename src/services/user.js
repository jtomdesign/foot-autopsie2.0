import { api } from "./api";
import { getSessionUser } from "./auth";

const uid = async () => (await getSessionUser())?.id ?? null;

// ---------- Profile ----------

export const getProfile = async () => {
  try {
    return await api.get("/api/profile");
  } catch {
    return null;
  }
};

export const updateProfile = async fields => {
  const payload = { ...fields };
  if (payload.fullName !== undefined && payload.full_name === undefined) {
    payload.full_name = payload.fullName;
    delete payload.fullName;
  }
  if (payload.avatarUrl !== undefined && payload.avatar_url === undefined) {
    payload.avatar_url = payload.avatarUrl;
    delete payload.avatarUrl;
  }
  await api.patch("/api/profile", payload);
};

// ---------- Favorites ----------

export const getFavorites = async type => {
  if (!(await uid())) return [];
  const q = type ? `?type=${encodeURIComponent(type)}` : "";
  return (await api.get(`/api/favorites${q}`)) ?? [];
};

export const toggleFavorite = async ({ entityType, entityId, entityName, entityLogo }) => {
  const res = await api.post("/api/favorites", {
    entityType, entityId, entityName, entityLogo,
  });
  return Boolean(res?.favorited);
};

export const isFavorite = async ({ entityType, entityId }) => {
  const favs = await getFavorites(entityType);
  return (favs ?? []).some(f => String(f.entity_id) === String(entityId));
};

export const removeFavorite = async favId => {
  await api.delete(`/api/favorites/${favId}`);
};

/**
 * Public follower count for an entity (team/player/competition/match).
 */
export const getEntityFollowerCount = async ({ entityType, entityId }) => {
  if (!entityType || entityId == null) return null;
  try {
    const res = await api.get(
      `/api/followers/count?type=${encodeURIComponent(entityType)}&id=${encodeURIComponent(entityId)}`,
    );
    return Number(res?.count ?? 0);
  } catch {
    return null;
  }
};

// ---------- Saved articles ----------

export const getSavedArticles = async () => {
  if (!(await uid())) return [];
  return (await api.get("/api/saved-articles")) ?? [];
};

export const toggleSavedArticle = async postId => {
  const res = await api.post("/api/saved-articles", { postId });
  return Boolean(res?.saved);
};

export const isArticleSaved = async postId => {
  if (!(await uid())) return false;
  try {
    const res = await api.get(`/api/saved-articles/check?post_id=${postId}`);
    return Boolean(res?.saved);
  } catch {
    return false;
  }
};

export const unsaveArticle = async saveId => {
  await api.delete(`/api/saved-articles/${saveId}`);
};

// ---------- Comments (articles + matches) ----------

export const getEntityComments = async (entityType, entityId) => {
  const t = entityType === "match" ? "match" : "post";
  return (
    (await api.get(
      `/api/comments?type=${t}&id=${encodeURIComponent(entityId)}`,
    )) ?? []
  );
};

export const getComments = postId => getEntityComments("post", postId);

export const addEntityComment = async ({
  entityType = "post",
  entityId,
  content,
  parentId = null,
}) => {
  const t = entityType === "match" ? "match" : "post";
  const body = { entityType: t, content: content.trim(), parentId };
  if (t === "match") body.matchId = Number(entityId);
  else body.postId = entityId;
  return api.post("/api/comments", body);
};

export const addComment = ({ postId, ...vars }) =>
  addEntityComment({ ...vars, entityType: "post", entityId: postId });

export const updateEntityComment = async (entityType, commentId, content) => {
  const t = entityType === "match" ? "match" : "post";
  await api.patch(`/api/comments/${commentId}?type=${t}`, { content: content.trim() });
};

export const updateComment = (commentId, content) =>
  updateEntityComment("post", commentId, content);

export const deleteEntityComment = async (entityType, commentId) => {
  const t = entityType === "match" ? "match" : "post";
  await api.delete(`/api/comments/${commentId}?type=${t}`);
};

export const deleteComment = (commentId, entityType = "post") =>
  deleteEntityComment(entityType, commentId);

export const moderateComment = async (commentId, status, entityType = "post") => {
  const t = entityType === "match" ? "match" : "post";
  await api.patch(`/api/comments/${commentId}?type=${t}`, { status });
};

export const getCommentAuthors = async userIds => {
  if (!userIds?.length) return {};
  const rows = await api.get(`/api/comment-authors?ids=${userIds.join(",")}`);
  const map = {};
  (rows ?? []).forEach(p => (map[p.id] = p));
  return map;
};

export const getAllCommentsForAdmin = async () => {
  return (await api.get("/api/admin/comments")) ?? [];
};

// ---------- Comment likes ----------

export const getCommentLikes = async commentIds => {
  if (!commentIds?.length) return { counts: {}, mine: {} };
  return api.get(`/api/comment-likes?ids=${commentIds.join(",")}`);
};

export const toggleCommentLike = async commentId => {
  const res = await api.post(`/api/comments/${commentId}/like`, {});
  return Boolean(res?.liked);
};

// ---------- Comment reports ----------

export const reportComment = async ({ commentId, reason }) => {
  await api.post(`/api/comments/${commentId}/report`, { reason });
};

// ---------- Notifications ----------

export const getNotifications = async () => {
  if (!(await uid())) return [];
  return (await api.get("/api/notifications")) ?? [];
};

export const unreadCount = async () => {
  if (!(await uid())) return 0;
  try {
    const res = await api.get("/api/notifications/unread-count");
    return Number(res?.count ?? 0);
  } catch {
    return 0;
  }
};

export const markNotificationRead = async notifId => {
  await api.patch(`/api/notifications/${notifId}`, { read: true });
};

export const markAllNotificationsRead = async () => {
  await api.post("/api/notifications/read-all", {});
};

export const deleteNotification = async notifId => {
  await api.delete(`/api/notifications/${notifId}`);
};

export const notify = async ({ userId, type, title, message, targetUrl }) => {
  if (!userId) return;
  await api.post("/api/notify", { userId, type, title, message, targetUrl }).catch(() => {});
};

export const adminBroadcastNotification = async ({
  title,
  message,
  targetUrl,
  type = "announcement",
}) => {
  const res = await api.post("/api/admin/broadcast", {
    title, message, targetUrl, type,
  });
  return Number(res?.count ?? 0);
};

// ---------- Admin: user directory ----------

export const adminListUsers = async () => {
  return (await api.get("/api/admin/users")) ?? [];
};

export const adminTopFollowed = async () => {
  return (await api.get("/api/admin/top-followed")) ?? { teams: [], players: [] };
};

export const adminSetUserRole = async (userId, role) => {
  await api.patch(`/api/admin/users/${userId}/role`, { role });
};

// ---------- Admin: contact messages ----------

export const getContactMessages = async () => {
  return (await api.get("/api/admin/contact-messages")) ?? [];
};

export const deleteContactMessage = async id => {
  await api.delete(`/api/admin/contact-messages/${id}`);
};

export const submitContactMessage = async ({ name, email, subject, message }) => {
  await api.post("/api/contact", { name, email, subject, message });
};
