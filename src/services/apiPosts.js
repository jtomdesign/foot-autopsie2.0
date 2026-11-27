import { api } from "./api";

// ---------- Public reads ----------

/** Published articles for the public site (scheduled posts appear once due). */
export const getPublishedPosts = async function () {
  return (await api.get("/api/posts")) ?? [];
};

export const getPublishedPostBySlug = async function (slug) {
  return api.get(`/api/posts/${encodeURIComponent(slug)}`);
};

export const searchPublishedPosts = async function (q) {
  return (await api.get(`/api/posts/search?q=${encodeURIComponent(q)}`)) ?? [];
};

// ---------- Admin reads ----------

export const getPosts = async function () {
  return (await api.get("/api/admin/posts")) ?? [];
};

export const getPostById = async function (id) {
  return api.get(`/api/admin/posts/${id}`);
};

// ---------- Posts mutations ----------

/** Upload an image and return its public URL. */
export const uploadPostImage = async function (file) {
  const { url } = await api.upload(file);
  return url;
};

/**
 * Create or update a post.
 * newPost.featuredImage may be a File (upload), an existing URL, or empty.
 */
export const CreateEditPost = async function (newPost, id) {
  const payload = { ...newPost };
  delete payload.featuredImageFile;

  let imagePath = payload.featuredImage;
  if (payload.featuredImage instanceof File) {
    imagePath = await uploadPostImage(payload.featuredImage);
  }
  payload.featuredImage = imagePath || null;

  if (payload.categoryId === "") payload.categoryId = null;
  if (payload.authorId === "") payload.authorId = null;
  if (!payload.imageCredit) delete payload.imageCredit;
  for (const k of ["title_en", "excerpt_en", "content_en"]) {
    if (!payload[k]) delete payload[k];
  }

  if (!id) return api.post("/api/admin/posts", payload);
  return api.patch(`/api/admin/posts/${id}`, payload);
};

/** Increment the public view counter for an article (fire-and-forget). */
export const incrementPostView = async function (id) {
  await api.post(`/api/posts/${id}/views`, {}).catch(() => {});
};

export const deletePost = async function (id) {
  await api.delete(`/api/admin/posts/${id}`);
};

// ---------- Categories ----------

export const getCategories = async function () {
  return (await api.get("/api/categories")) ?? [];
};

export const createCategory = async function (category) {
  return api.post("/api/admin/categories", category);
};

export const updateCategory = async function ({ id, ...fields }) {
  return api.patch(`/api/admin/categories/${id}`, fields);
};

export const deleteCategory = async function (id) {
  await api.delete(`/api/admin/categories/${id}`);
};
