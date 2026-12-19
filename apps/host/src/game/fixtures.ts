// Små testdata for ren logikk.
import type { LineView, NoteView, Player } from "@salmestar/protocol";

export const note = (startMs: number, endMs: number, midi: number, text = "la", kind: NoteView["kind"] = "normal"): NoteView => ({
  startMs,
  endMs,
  midi,
  text,
  kind,
});

export const line = (...notes: NoteView[]): LineView => ({
  startMs: notes[0]!.startMs,
  endMs: notes[notes.length - 1]!.endMs,
  notes,
});

export const player = (id: string, name = id, color = "#1d4ed8"): Player => ({
  id,
  name,
  color,
  avatar: "orgel",
  source: { kind: "phone" },
  latencyMs: 0,
  connected: true,
});
