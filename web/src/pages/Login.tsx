import { useState, type FormEvent } from "react";
import { useLogin } from "../api/client";

export function LoginPage() {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const login = useLogin();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    login.mutate({ username, password });
  };
  return (
    <section className="login">
      <h1>Sign in</h1>
      <p>whomay keeps who may do what. Sign in with your console account.</p>
      <form className="form" onSubmit={submit}>
        <label>
          Username
          <input type="text" autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} autoFocus required />
        </label>
        <label>
          Password
          <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
        </label>
        {login.isError && <div className="notice bad">{login.error.message === "sign in required" ? "Wrong username or password." : login.error.message}</div>}
        <div><button type="submit" disabled={login.isPending}>{login.isPending ? "Signing in…" : "Sign in"}</button></div>
      </form>
      <p className="muted small">
        No account yet? An admin creates one, or on a fresh install set <code>WHOMAY_BOOTSTRAP_ADMIN_PASSWORD</code> and sign in as <code>admin</code>.
      </p>
    </section>
  );
}
