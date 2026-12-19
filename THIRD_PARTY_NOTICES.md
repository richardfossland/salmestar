# Tredjepartskode i SalmeStar

| Hva | Hvor i SalmeStar | Kilde | Lisens |
| --- | --- | --- | --- |
| Encore-kjernen (parser, tonehøyde, poeng) | `crates/encore-core/` | https://github.com/lagmoellertim/encore, commit i `crates/encore-core/UPSTREAM` | MIT, © 2026 Tim-Luca Lagmöller, se `crates/encore-core/LICENSE` |
| Symphonia-oppsett for dekoding (probing, spor, pakker → stereo f32) | `src-tauri/src/audio/decode.rs` | https://github.com/lagmoellertim/encore, `crates/encore-audio/src/decode.rs`, commit `8223b56` | MIT, © 2026 Tim-Luca Lagmöller, lisensteksten står i `crates/encore-core/LICENSE` |
| Arkitekturidéer for cpal-inngang og lydtråden (én strøm per enhet delt av flere kanaler, analyse utenfor callbacken, tellende allokator i test). Koden er skrevet på nytt. | `src-tauri/src/audio/input.rs`, `alloc_guard.rs` | `encore-audio/src/input.rs`, `input/capture.rs`, `tests/rt_alloc.rs` | MIT, © 2026 Tim-Luca Lagmöller, se `crates/encore-core/LICENSE` |
| pitchy 4.1.0 og fft.js 4.0.4, bundlet inn i `static/pitch-worklet.js` (kun fase 0-testen) | `spike/phone-mic/static/pitch-worklet.js` | https://github.com/ianprime0509/pitchy og https://github.com/indutny/fft.js | MIT (pitchy © 2018–2021 Ian Johnson; fft.js © Fedor Indutny), lisenstekst i `spike/phone-mic/static/LICENSES.txt` |
| pitchy 4.1.0 og fft.js 4.0.4, bundlet inn i W0-testsidens worklet | `worker/spike/pitch-worklet.js` | https://github.com/ianprime0509/pitchy og https://github.com/indutny/fft.js | MIT (pitchy © 2018–2021 Ian Johnson; fft.js © Fedor Indutny), lisenstekst i `worker/spike/LICENSES.txt` |
| qrcode-generator 2.x, kopiert inn som `/spike/qrcode.js` av `worker/scripts/assemble.mjs` (bare W0-testsidene) | `worker/public/spike/qrcode.js` (bygget) | https://github.com/kazuhikoarase/qrcode-generator | MIT, © 2009 Kazuhiko Arase, lisenstekst i `worker/spike/LICENSES.txt` |

Legg til en rad for hver fil eller modul som kopieres eller tilpasses fra andre prosjekter. GPL-kode skal ikke inn.

Avhengigheter hentet som crates (ikke kopiert kode): `cpal` (Apache-2.0), `symphonia` (MPL-2.0), `rtrb` (MIT/Apache-2.0), `crossbeam-channel` (MIT/Apache-2.0). Lisensene følger crate-ene.
