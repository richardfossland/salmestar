// Ren logikk: hvilke deler av tonekurven som skal tegnes, og i hvilken stil.
import type { LineView } from "@salmestar/protocol";
import type { PitchPoint } from "./state";
import { noteAt } from "./timeline";

/** Største hull mellom to rammer som fortsatt tegnes som én sammenhengende strek. */
export const MAX_TRAIL_GAP_MS = 90;

/** Treffer-stil gjelder bare for noter som teller: aldri over frie noter, selv om `hit` skulle være sann. */
export function isHitPoint(lines: readonly LineView[], pt: PitchPoint): boolean {
  if (!pt.hit || pt.midi === null) return false;
  return noteAt(lines, pt.t)?.kind !== "freestyle";
}

export interface TrailSegments {
  /** Flate tall: t0, midi0, t1, midi1, … for hvert linjestykke. */
  miss: number[];
  hit: number[];
}

/**
 * Deler kurven i linjestykker. Et stykke krever at tiden går fremover (`t > forrige.t`, så et
 * bakoverhopp aldri gir en strek baklengs), at begge punktene har tone, og et lite hull.
 * `fromT`: hopp over stykker som slutter før dette (utenfor synlig område).
 */
export function trailSegments(trail: readonly PitchPoint[], lines: readonly LineView[], fromT: number): TrailSegments {
  const miss: number[] = [];
  const hit: number[] = [];
  let prev: PitchPoint | null = null;
  for (const pt of trail) {
    if (prev && pt.t >= fromT && pt.midi !== null && prev.midi !== null) {
      const dt = pt.t - prev.t;
      if (dt > 0 && dt <= MAX_TRAIL_GAP_MS) {
        (isHitPoint(lines, pt) ? hit : miss).push(prev.t, prev.midi, pt.t, pt.midi);
      }
    }
    prev = pt;
  }
  return { miss, hit };
}
