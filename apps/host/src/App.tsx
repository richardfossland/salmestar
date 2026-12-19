import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "preact/hooks";

interface AppInfo {
  version: string;
  protocolVersion: number;
}

// Plassholder fra bølge 0. Skjermene (lobby, sangvalg, spill …) kommer i apps/host/src/screens/.
export function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    invoke<AppInfo>("app_info").then(setInfo, (e) => setError(String(e)));
  }, []);

  return (
    <main class="title">
      <h1>SalmeStar</h1>
      <p>{info ? `Versjon ${info.version} · protokoll ${info.protocolVersion}` : error ?? "Starter …"}</p>
    </main>
  );
}
