# Tredjepartskode i SalmeStar

| Hva | Hvor i SalmeStar | Kilde | Lisens |
| --- | --- | --- | --- |
| Encore-kjernen (parser, tonehøyde, poeng) | `crates/encore-core/` | https://github.com/lagmoellertim/encore, commit i `crates/encore-core/UPSTREAM` | MIT, © 2026 Tim-Luca Lagmöller, se `crates/encore-core/LICENSE` |
| pitchy 4.1.0 og fft.js 4.0.4, bundlet inn i `static/pitch-worklet.js` (kun fase 0-testen) | `spike/phone-mic/static/pitch-worklet.js` | https://github.com/ianprime0509/pitchy og https://github.com/indutny/fft.js | MIT (pitchy © 2018–2021 Ian Johnson; fft.js © Fedor Indutny) |

Legg til en rad for hver fil eller modul som kopieres eller tilpasses fra andre prosjekter. GPL-kode skal ikke inn.
