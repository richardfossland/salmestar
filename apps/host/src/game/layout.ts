// Ren logikk: hvor ting står på skjermen for 1–4 spillere og 1–2 tekstblokker.

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface LaneLayout {
  /** Spillerfeltet til venstre (navn, avatar, poeng, combo). */
  card: Rect;
  /** Notebanen til høyre. */
  highway: Rect;
}

export interface ScreenLayout {
  width: number;
  height: number;
  margin: number;
  header: Rect;
  lanes: LaneLayout[];
  /** Én tekstblokk per stemme som er i bruk (1 eller 2). */
  lyrics: Rect[];
}

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));

export function computeLayout(width: number, height: number, laneCount: number, lyricBlocks: number): ScreenLayout {
  const lanesN = clamp(Math.round(laneCount), 1, 4);
  const blocks = clamp(Math.round(lyricBlocks), 1, 2);
  const margin = Math.round(Math.min(width, height) * 0.025);

  const header: Rect = { x: margin, y: margin, w: width - 2 * margin, h: Math.round(height * 0.07) };

  const lyricsH = Math.round(height * (blocks === 2 ? 0.3 : 0.2));
  const lyricsTop = height - margin - lyricsH;
  const lyrics: Rect[] = [];
  for (let i = 0; i < blocks; i++) {
    const bh = lyricsH / blocks;
    lyrics.push({ x: margin, y: Math.round(lyricsTop + i * bh), w: width - 2 * margin, h: Math.round(bh) });
  }

  const areaTop = header.y + header.h + Math.round(margin * 0.5);
  const areaBottom = lyricsTop - margin;
  const area = Math.max(0, areaBottom - areaTop);
  const gap = Math.round(margin * 0.6);
  const laneH = Math.min(Math.floor((area - gap * (lanesN - 1)) / lanesN), Math.round(height * 0.4));
  const used = laneH * lanesN + gap * (lanesN - 1);
  const top0 = areaTop + Math.round((area - used) / 2);

  const cardW = Math.round(clamp(width * 0.2, 200, 400));
  const hwX = margin + cardW + Math.round(margin * 0.4);
  const lanes: LaneLayout[] = [];
  for (let i = 0; i < lanesN; i++) {
    const y = top0 + i * (laneH + gap);
    lanes.push({
      card: { x: margin, y, w: cardW, h: laneH },
      highway: { x: hwX, y, w: width - margin - hwX, h: laneH },
    });
  }
  return { width, height, margin, header, lanes, lyrics };
}
