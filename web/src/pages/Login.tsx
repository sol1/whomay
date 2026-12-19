import { useState, type FormEvent } from "react";
import { useSearchParams } from "react-router";
import { useAuthConfig, useLogin, useSetup } from "../api/client";

const REASONS: Record<string, string> = {
  no_account: "Your sign-in worked, but whomay has no login for that email, and this whomay only makes logins by hand. Ask an admin to add you.",
  no_email: "The identity provider did not say what your email is, so whomay cannot tell who you are.",
  disabled: "Your whomay login is disabled.",
  refused: "The identity provider did not let you sign in.",
  expired: "That sign-in took too long or was already used. Try again.",
  provider: "The identity provider could not be reached or answered badly. Try again, or sign in with a password.",
  no_group: "Your sign-in worked, but none of your groups at the identity provider maps to a whomay group, and this whomay only lets in people who have one. Ask an admin.",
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
  if (config.data && !config.data.users_exist) return <SetupPage />;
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
    </section>
  );
}

/** A fresh install: nobody can sign in until the first admin exists. */
function SetupPage() {
  const [username, setUsername] = useState("admin");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const setup = useSetup();
  const mismatch = again.length > 0 && again !== password;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (mismatch) return;
    setup.mutate({ username, display_name: displayName, password });
  };
  return (
    <section className="login">
      <h1>Set up whomay</h1>
      <p>Nobody can sign in yet. Create the first admin; it adds sources, apps, settings and other logins from the console.</p>
      <form className="form" onSubmit={submit}>
        <label>
          Username
          <input type="text" autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} required />
        </label>
        <label>
          Your name
          <input type="text" autoComplete="name" value={displayName} onChange={(e) => setDisplayName(e.target.value)} placeholder="Shown on what you decide" />
        </label>
        <label>
          Password
          <input type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={10} />
          <span className="hint">At least 10 characters.</span>
        </label>
        <label>
          Password again
          <input type="password" autoComplete="new-password" value={again} onChange={(e) => setAgain(e.target.value)} required />
          {mismatch && <span className="hint attention">The passwords differ.</span>}
        </label>
        {setup.isError && <div className="notice bad">{setup.error.message}</div>}
        <div><button type="submit" disabled={setup.isPending || mismatch}>{setup.isPending ? "Creating…" : "Create the admin and sign in"}</button></div>
      </form>
    </section>
  );
}
