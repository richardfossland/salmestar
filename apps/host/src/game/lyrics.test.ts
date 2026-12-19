import { describe, expect, it } from "vitest";
import { line, note } from "./fixtures";
import { displayLine, layoutSyllables, lineText, markerPosition, syllableProgress } from "./lyrics";

const lines = [
  line(note(1000, 1500, 60, "Hal"), note(1500, 2000, 62, "le-")),
  line(note(3000, 3500, 64, "lu "), note(3500, 4000, 65, "jah")),
  line(note(4100, 4600, 67, "Amen")),
];

describe("displayLine", () => {
  it("før første linje er første linje kommende", () => {
    expect(displayLine(lines, 0)).toEqual({ index: 0, nextIndex: 1, phase: "upcoming" });
  });
  it("mens en linje synges er den aktiv, og neste vises under", () => {
    expect(displayLine(lines, 1200)).toEqual({ index: 0, nextIndex: 1, phase: "active" });
  });
  it("ferdig linje står igjen en kort stund", () => {
    expect(displayLine(lines, 2100)?.index).toBe(0);
    expect(displayLine(lines, 2100)?.phase).toBe("hold");
  });
  it("bytter til neste linje etter holdtiden, og den er kommende", () => {
    expect(displayLine(lines, 2400)).toEqual({ index: 1, nextIndex: 2, phase: "upcoming" });
  });
  it("neste linje tar over så snart den starter, selv i holdtiden", () => {
    const tight = [line(note(0, 1000, 60)), line(note(1100, 2000, 62))];
    expect(displayLine(tight, 1150)?.index).toBe(1);
    expect(displayLine(tight, 1150)?.phase).toBe("active");
  });
  it("siste linje blir stående, uten neste", () => {
    expect(displayLine(lines, 99_000)).toEqual({ index: 2, nextIndex: null, phase: "hold" });
  });
  it("tom sang gir null", () => {
    expect(displayLine([], 0)).toBeNull();
  });
});

describe("stavelsesmarkør", () => {
  const notes = lines[0]!.notes;
  it("fremdrift går fra 0 til 1 over noten", () => {
    expect(syllableProgress(notes[0]!, 1000)).toBe(0);
    expect(syllableProgress(notes[0]!, 1250)).toBeCloseTo(0.5);
    expect(syllableProgress(notes[0]!, 1500)).toBe(1);
    expect(syllableProgress(notes[0]!, 9999)).toBe(1);
  });
  it("før linjen står markøren på første stavelse", () => {
    expect(markerPosition(notes, 500)).toEqual({ index: 0, progress: 0 });
  });
  it("midt i en stavelse", () => {
    const m = markerPosition(notes, 1750);
    expect(m.index).toBe(1);
    expect(m.progress).toBeCloseTo(0.5);
  });
  it("etter siste stavelse er alt sunget", () => {
    expect(markerPosition(notes, 5000)).toEqual({ index: 2, progress: 0 });
  });
  it("hull mellom stavelser: markøren venter på starten av neste", () => {
    const gap = [note(0, 100, 60, "a"), note(500, 600, 60, "b")];
    expect(markerPosition(gap, 300)).toEqual({ index: 1, progress: 0 });
  });
});

describe("layoutSyllables", () => {
  // Hvert tegn er 10 px bredt.
  const measure = (s: string) => s.length * 10;
  it("plasserer stavelser etter hverandre", () => {
    const boxes = layoutSyllables(["Hal", "le", "lu"], measure);
    expect(boxes.map((b) => b.x)).toEqual([0, 30, 50]);
    expect(boxes.map((b) => b.width)).toEqual([30, 20, 20]);
  });
  it("mellomrom i teksten skyver neste stavelse, men måles ikke som synlig bredde", () => {
    const boxes = layoutSyllables(["lu ", "jah"], measure);
    expect(boxes[0]).toEqual({ x: 0, width: 20, text: "lu" });
    expect(boxes[1]).toEqual({ x: 30, width: 30, text: "jah" });
  });
  it("ledende mellomrom flytter x", () => {
    const boxes = layoutSyllables(["a", " b"], measure);
    expect(boxes[1]).toEqual({ x: 20, width: 10, text: "b" });
  });
  it("lineText slår sammen stavelser", () => {
    expect(lineText(lines[1]!)).toBe("lu jah");
  });
});
