import type { Difficulty, GameMode } from "@salmestar/protocol";
import { useEffect, useState } from "preact/hooks";
import type { InputChoice, InputDeviceInfo, SongSummary } from "../../api";
import { uiText } from "../../uiText";
import type { StartBackend } from "./backend";
import { buildRequest, defaultPlayer, MAX_PLAYERS, type PlayerDraft } from "./setup";

const t = uiText.start;
const FAKE_LEVELS = [100, 70, 30];

interface Props {
  backend: StartBackend;
  onStarted: () => void;
}

/** Velg sang, spillere og mikrofon, og start runden. Erstattes av lobby og sangvalg senere. */
export function StartScreen({ backend, onStarted }: Props) {
  const [songs, setSongs] = useState<SongSummary[] | null>(null);
  const [inputs, setInputs] = useState<InputDeviceInfo[]>([]);
  const [songDir, setSongDir] = useState<string>("");
  const [difficulty, setDifficulty] = useState<Difficulty>("medium");
  const [singAlong, setSingAlong] = useState(false);
  const [players, setPlayers] = useState<PlayerDraft[]>([defaultPlayer(0)]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    backend.listSongs().then((s) => {
      setSongs(s);
      if (s[0]) setSongDir(s[0].dir);
    }, (e) => setError(String(e)));
    backend.listInputs().then(setInputs, (e) => setError(String(e)));
  }, []);

  const song = songs?.find((s) => s.dir === songDir);
  const update = (i: number, patch: Partial<PlayerDraft>) =>
    setPlayers((ps) => ps.map((p, j) => (j === i ? { ...p, ...patch } : p)));

  const start = async () => {
    if (!song) return;
    setBusy(true);
    setError(null);
    const mode: GameMode = singAlong ? "singAlong" : "duel";
    try {
      // Kalles direkte fra klikket: nettleseren lager lydkonteksten før første await.
      await backend.start(buildRequest(song, players, difficulty, mode, backend.hostLatencyMs));
      onStarted();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };

  return (
    <main class="start">
      <h1>SalmeStar</h1>
      <section>
        <h2>{t.overskrift}</h2>
        {songs && songs.length === 0 && <p>{backend.channels ? t.ingenSanger : t.ingenSangerWeb}</p>}
        <ul class="songs">
          {songs?.map((s) => (
            <li key={s.dir}>
              <button class={s.dir === songDir ? "song selected" : "song"} onClick={() => setSongDir(s.dir)}>
                <strong>{s.title}</strong> <span>{s.artist}</span>
                {s.parts.length > 1 && <em> · duett</em>}
              </button>
            </li>
          ))}
        </ul>
      </section>

      <section class="row">
        <label>
          {t.vanskelighet}{" "}
          <select value={difficulty} onChange={(e) => setDifficulty(e.currentTarget.value as Difficulty)}>
            <option value="easy">{t.lett}</option>
            <option value="medium">{t.middels}</option>
            <option value="hard">{t.vanskelig}</option>
          </select>
        </label>
        <label>
          <input type="checkbox" checked={singAlong} onChange={(e) => setSingAlong(e.currentTarget.checked)} />{" "}
          {t.allsang}
        </label>
      </section>

      <section>
        <h2>{t.spillere}</h2>
        {players.map((p, i) => (
          <div class="player" key={p.id} style={{ borderColor: p.color }}>
            <input
              aria-label={t.navn}
              value={p.name}
              onInput={(e) => update(i, { name: e.currentTarget.value })}
            />
            <select
              aria-label={t.mikrofon}
              value={inputKey(p.input)}
              onChange={(e) => update(i, { input: parseInputKey(e.currentTarget.value) })}
            >
              {inputs.map((d) => (
                <option key={d.id} value={`host:${d.id}`}>
                  {d.name}
                  {d.isDefault ? " ★" : ""}
                </option>
              ))}
              {FAKE_LEVELS.map((n) => (
                <option key={n} value={`fake:${n}`}>
                  {uiText.falskSanger(n)}
                </option>
              ))}
            </select>
            {p.input.kind === "host" && backend.channels && (
              <label>
                {t.kanal}{" "}
                <select
                  value={p.input.channel}
                  onChange={(e) =>
                    p.input.kind === "host" &&
                    update(i, { input: { ...p.input, channel: Number(e.currentTarget.value) } })
                  }
                >
                  {channelsFor(p.input.deviceId, inputs).map((c) => (
                    <option key={c} value={c}>
                      {c}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {song && song.parts.length > 1 && !singAlong && (
              <label>
                {t.stemme}{" "}
                <select value={p.trackIndex} onChange={(e) => update(i, { trackIndex: Number(e.currentTarget.value) })}>
                  {song.parts.map((name, k) => (
                    <option key={k} value={k}>
                      {name || `P${k + 1}`}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {players.length > 1 && (
              <button class="link" onClick={() => setPlayers((ps) => ps.filter((_, j) => j !== i))}>
                {t.fjern}
              </button>
            )}
          </div>
        ))}
        {players.length < MAX_PLAYERS && (
          <button class="link" onClick={() => setPlayers((ps) => [...ps, defaultPlayer(ps.length)])}>
            + {t.leggTilSpiller}
          </button>
        )}
      </section>

      {error && <p class="error">{error}</p>}
      <button class="primary" disabled={!song || busy} onClick={start}>
        {busy ? t.starter : t.start}
      </button>
    </main>
  );
}

function inputKey(input: InputChoice): string {
  return input.kind === "host" ? `host:${input.deviceId}` : `fake:${Math.round(input.accuracy * 100)}`;
}

function parseInputKey(key: string): InputChoice {
  if (key.startsWith("fake:")) return { kind: "fake", accuracy: Number(key.slice(5)) / 100, octaveShift: 0 };
  return { kind: "host", deviceId: key.slice(5), channel: 1 };
}

function channelsFor(deviceId: string, inputs: InputDeviceInfo[]): number[] {
  const n = inputs.find((d) => d.id === deviceId)?.channels ?? 1;
  return Array.from({ length: Math.max(1, n) }, (_, i) => i + 1);
}
