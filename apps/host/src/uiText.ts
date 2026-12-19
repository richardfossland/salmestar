// Brukertekst på storskjermen. Selve teksten ligger i content/ui.nb.json, så den kan redigeres uten kode.
import type { LineRating } from "@salmestar/protocol";
import ui from "../../../content/ui.nb.json";

export const uiText = {
  /** Ordet som vises etter en ferdig linje. */
  rating: ui.rangering satisfies Record<LineRating, string>,
  resultat: ui.resultat,
  venterTittel: ui.venter.tittel,
  venterTekst: ui.venter.tekst,
  /** «Kombo ×5». */
  kombo: (n: number): string => ui.kombo.replace("{n}", String(n)),
  /** Sangvalg og oppsett før runden. */
  start: ui.start,
  falskSanger: (prosent: number): string => ui.start.falskSanger.replace("{n}", String(prosent)),
  mikrofonNavn: (n: number): string => ui.start.mikrofonNavn.replace("{n}", String(n)),
};
