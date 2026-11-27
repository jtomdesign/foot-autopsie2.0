import { api } from "./api";

function toAppUser(u) {
  return {
    id: u.id,
    name: u.name ?? u.username ?? u.email?.split("@")[0] ?? "User",
    email: u.email,
    createdAt: u.createdAt ?? u.created_at,
    avatarUrl: u.avatarUrl ?? u.avatar_url ?? null,
    role: u.role ?? "user",
    username: u.username,
    fullName: u.fullName ?? u.full_name,
  };
}

export async function signIn({ email, password }) {
  const user = await api.post("/api/auth/login", { email, password });
  return toAppUser(user);
}

export async function signUp({ name, email, password }) {
  const user = await api.post("/api/auth/signup", { name, email, password });
  return toAppUser(user);
}

export async function requestPasswordReset(email) {
  await api.post("/api/auth/forgot-password", { email });
}

export async function updatePassword(token, password) {
  await api.post("/api/auth/reset-password", { token, password });
}

export async function signInWithGoogle() {
  window.location.href = "/api/auth/google";
}

export async function restoreSession() {
  try {
    const user = await api.get("/api/auth/me");
    return user ? toAppUser(user) : null;
  } catch {
    return null;
  }
}

export async function getSessionUser() {
  return restoreSession();
}

export async function signOut() {
  await api.post("/api/auth/logout", {}).catch(() => {});
}
