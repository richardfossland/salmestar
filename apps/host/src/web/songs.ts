// Sangene web-versjonen kjenner i W1: testsangene i songs-dev/, pakket med i bygget av Vite.
// I W3 kommer de frie salmene og egne sanger i nettleseren (se «Web-app først» i docs/PLAN.md).
import type { SongSummary } from "../api";

const txts = import.meta.glob<string>("../../../../songs-dev/*/song.txt", {
  query: "?raw",
  import: "default",
  eager: true,
});
const metas = import.meta.glob<string>("../../../../songs-dev/*/salmestar.json", {
  query: "?raw",
  import: "default",
  eager: true,
});
const audios = import.meta.glob<string>("../../../../songs-dev/*/*.{wav,mp3,m4a,ogg}", {
  query: "?url",
  import: "default",
  eager: true,
});

/** En sang med alt runden trenger. */
export interface WebSong {
  summary: SongSummary;
  txt: string;
  metaJson: string;
  audioUrl: string;
}

/** Leser UltraStar-hodet (`#NØKKEL:verdi`) uten å parse notene. Parseren i Rust gjør resten. */
export function parseHeader(txt: string): Map<string, string> {
  const h = new Map<string, string>();
  for (const line of txt.split(/\r?\n/)) {
    const m = /^#([A-Z0-9]+):(.*)$/.exec(line.trim());
    if (m) h.set(m[1]!, m[2]!.trim());
  }
  return h;
}

/** Bygger sanglista fra filene. Eksportert for test; `webSongs()` bruker filene i bygget. */
export function buildSongs(
  txtFiles: Record<string, string>,
  metaFiles: Record<string, string>,
  audioFiles: Record<string, string>,
): WebSong[] {
  const songs: WebSong[] = [];
  for (const [path, txt] of Object.entries(txtFiles)) {
    const dir = path.slice(0, path.lastIndexOf("/"));
    const metaJson = metaFiles[`${dir}/salmestar.json`];
    const h = parseHeader(txt);
    const audioName = h.get("MP3") ?? h.get("AUDIO");
    const audioUrl = audioName ? audioFiles[`${dir}/${audioName}`] : undefined;
    if (!metaJson || !audioUrl) continue;
    const id = (JSON.parse(metaJson) as { id?: string }).id ?? dir.slice(dir.lastIndexOf("/") + 1);
    const duet = /^P2\s*$/m.test(txt);
    const parts = duet
      ? [h.get("DUETSINGERP1") ?? h.get("P1") ?? "P1", h.get("DUETSINGERP2") ?? h.get("P2") ?? "P2"]
      : [""];
    songs.push({
      summary: { dir: id, id, title: h.get("TITLE") ?? id, artist: h.get("ARTIST") ?? "", durationMs: 0, parts },
      txt,
      metaJson,
      audioUrl,
    });
  }
  return songs.sort((a, b) => a.summary.title.localeCompare(b.summary.title, "nb"));
}

let cached: WebSong[] | null = null;
export function webSongs(): WebSong[] {
  cached ??= buildSongs(txts, metas, audios);
  return cached;
}
