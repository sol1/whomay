import { useState, type FormEvent } from "react";
import { useSearchParams } from "react-router";
import { useAuthConfig, useLogin } from "../api/client";

const REASONS: Record<string, string> = {
  no_account: "Your sign-in worked, but whomay has no login for that email and the people source does not know it. Ask an admin to add you.",
  no_email: "The identity provider did not say what your email is, so whomay cannot tell who you are.",
  disabled: "Your whomay login is disabled.",
  refused: "The identity provider did not let you sign in.",
  expired: "That sign-in took too long or was already used. Try again.",
  provider: "The identity provider could not be reached or answered badly. Try again, or sign in with a password.",
};

export function LoginPage() {
  const [params] = useSearchParams();
  const reason = params.get("login_error");
  const config = useAuthConfig();
  const sso = config.data?.sso ?? null;
  const [withPassword, setWithPassword] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const login = useLogin();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    login.mutate({ username, password });
  };
  const showForm = !sso || withPassword;
  return (
    <section className="login">
      <h1>Sign in</h1>
      <p>whomay keeps who may do what.{sso ? ` Sign in with ${sso}, as you do elsewhere.` : " Sign in with your console account."}</p>
      {reason && <div className="notice bad" style={{ marginBottom: "1rem" }}>{REASONS[reason] ?? "Sign-in failed."}</div>}
      {sso && (
        <div style={{ marginBottom: "1rem" }}>
          <a className="button" href="/api/v1/auth/oidc/start">Sign in with {sso}</a>
          {!withPassword && (
            <div style={{ marginTop: "0.75rem" }}>
              <button type="button" className="quiet" onClick={() => setWithPassword(true)}>Sign in with a password instead</button>
            </div>
          )}
        </div>
      )}
      {showForm && (
        <form className="form" onSubmit={submit}>
          <label>
            Username
            <input type="text" autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} autoFocus={!sso} required />
          </label>
          <label>
            Password
            <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
          </label>
          {login.isError && <div className="notice bad">{login.error.message === "sign in required" ? "Wrong username or password." : login.error.message}</div>}
          <div><button type="submit" disabled={login.isPending}>{login.isPending ? "Signing in…" : "Sign in"}</button></div>
        </form>
      )}
      {config.data && !config.data.users_exist && (
        <p className="muted small">
          No users exist yet. On a fresh install set <code>WHOMAY_BOOTSTRAP_ADMIN_PASSWORD</code> and sign in as <code>admin</code>, or create one with <code>whomay-server user create</code>.
        </p>
      )}
    </section>
  );
}
