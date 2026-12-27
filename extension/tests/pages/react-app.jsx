// A real React 19 app with controlled inputs, bundled by the e2e runner.
import { useState } from "react";
import { createRoot } from "react-dom/client";

function App() {
  const [user, setUser] = useState("");
  const [pass, setPass] = useState("");
  const [sent, setSent] = useState(null);
  return (
    <form onSubmit={(e) => { e.preventDefault(); setSent({ user, pass }); }}>
      <h1>Sign in</h1>
      <label htmlFor="email">Email or username</label>
      <input id="email" type="text" autoComplete="username" value={user} onChange={(e) => setUser(e.target.value)} />
      <label htmlFor="password">Password</label>
      <input id="password" type="password" autoComplete="current-password" value={pass} onChange={(e) => setPass(e.target.value)} />
      <button type="submit" disabled={!user || !pass}>Sign in</button>
      <pre id="state">{JSON.stringify({ user, pass: pass.length })}</pre>
      {sent && <pre id="sent">{JSON.stringify(sent)}</pre>}
    </form>
  );
}

createRoot(document.getElementById("root")).render(<App />);
