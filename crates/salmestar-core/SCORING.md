# Poengregler: Encore mot SalmeStar-planen

Plan: «Lydmotor, tonehøyde og poengberegning» i `docs/PLAN.md`. Kode: `src/session.rs`.
Mottoet er et morsomt spill, ikke regelrytteri. Der Encores regel er like god, beholder vi den.

`ScoringSession` bruker Encores `PitchPipeline` (aktiv note, stemmeport, oktavprojeksjon) og
`ScoreCalculator` (tidskreditt per note, bro over korte hull, linjerangering) uendret.
**Ingen endringer i `crates/encore-core`** (ingen rad i `PATCHES.md`).

| # | Tema | Encore | Planen | Valg |
| --- | --- | --- | --- | --- |
| 1 | Poengfordeling | 9 000 på vanlige noter, 1 000 på gylne (egen pott). Uten gylne noter går alle 10 000 til vanlige | 9 000 på alle noter etter lengde, gylne teller dobbelt. 1 000 som linjebonus | **SalmeStar.** Poengene regnes av `session.rs` fra Encores kreditt per note (`credited_ms`). En liten gylden note ville hos Encore være verdt langt mer enn dobbelt, og plan-regelen er enklere å forklare. Salmer har sjelden gylne noter |
| 2 | Linjebonus | Ingen poeng. Linjer rangeres bare (Good/Great/Perfect) | 1 000 delt likt på linjer med poengnoter. Full andel ved ≥ 90 % treff, lineært under | **SalmeStar**, oppå Encores `hit_ratio` per linje |
| 3 | Gylne noter | Telles som `golden`-treff, egen pott | Dobbel vekt | **SalmeStar** (se 1). Gylne rap-noter (`G`) teller også dobbelt |
| 4 | Rap | `R`/`G`: bare stemme kreves (`is_hit` er sann ved stemme) | Det samme | **Encore.** Samme regel |
| 5 | Frie noter | `F` gir ingen poeng, teller ikke i combo. Skjermtreffet er sant | Det samme | **Encore** for poeng. `Pitch.hit` er `false` over frie noter (tonekurven tegnes ikke som treff), men kurven (`midi`) sendes |
| 6 | Treff per ramme | Sunget tone rundet til hel halvtone. Toleransen er `f32` i `PipelineConfig`, men sammenlignes mot den avrundede tonen og mot den glattede visningstonen. Første 160 ms av hver note får +1 halvtone («onset scoop») | Avstand modulo 12, ±2 / ±1 / ±0,5 halvtone | **SalmeStar**, i `is_hit`: den målte, brøkdelte tonen (`filtered_midi`) mot noten, oktavfritt, grensen inkludert. Ingen onset scoop (den ville gjort Vanskelig til ±1,5). Encores `match_pitch` er urørt og ubrukt |
| 7 | Oktav | Oktavfritt, pluss oktavprojeksjon av markøren | Oktavfritt | **Encore** (oktav ±12 gir identisk poengsum, testet) |
| 8 | Stemmeport | Voicing: RMS ≥ 0,009 og klarhet ≥ 0,5 i noter (hysterese 0,40–0,58 ellers) | Klarhet > 0,8 og volum over støygrensen | **Encore.** 0,8 er for streng for ekte mikrofoner. Mobilen kan gi egne terskler før den sender `PitchFrame` |
| 9 | Slingringsmonn ved innsats | Ingen fast 80 ms. Men: korte noter har ±50 ms ved kantene, og hull der sangeren er hørbar men uten klar tone kreditteres inntil 150 ms før en rekke på 5 treff (`BRIDGE_MS`) | 80 ms i starten av hver note | **Encore.** Sen innsats på inntil 80 ms gir full uttelling i testene (`late_ms` 0, 40 og 80 gir ≥ 9 500). Sen innsats uten hørbar lyd før tonen blir ikke kreditert |
| 10 | Combo | Note med ≥ 50 % kreditt øker combo | Over 80 % | **SalmeStar**: `COMBO_RATIO = 0.8`, telt i `Track::update_combo` fra Encores `is_settled`. Combo gir ikke poeng |
| 11 | Linjerangering | Perfect ≥ 95 %, Great ≥ 75 %, Good ≥ 50 %, ellers ingen | Protokollen har fem trinn | **Encore** for de tre øverste. Under 50 %: Ok ≥ 25 %, ellers Poor. Linje uten lyd: Poor. Linjer med bare frie noter rangeres ikke |
| 12 | Forsinkelse | `mic_latency_ms` trekkes fra sangposisjonen | Spillerens `latency_ms` trekkes fra | **Encore.** `Player.latency_ms` settes inn i pipelinen, `set_latency` oppdaterer etter kalibrering |
| 13 | Tid-hopp | Rammer med hull > 100 ms, eller bakover i tid, gir ingen kreditt | – | **Encore** |
| 14 | Titler | `RatingGrade` med engelske navn | `content/titles.nb.json` | **SalmeStar** (`Titles`). `RatingGrade` brukes ikke |
| 15 | Allsang | Ikke med | Beste treff per ramme over alle mikrofoner, felles poeng | **SalmeStar**, se under |

## Allsang

Alle mikrofoner går gjennom hver sin `PitchPipeline` (egen forsinkelse), men deler ett poengregnskap
(`Track`). Alle spillere må synge samme stemme (`track_index`); ellers avviser `ScoringSession::new`
oppsettet med `SingAlongTrackMismatch`. Rammene samles i bøtter på 20 ms (`SING_ALONG_SLOT_MS`) etter
egen sangtid (`t` minus `latency_ms`).

En bøtte mates til Encore først når **alle aktive mikrofoner har levert forbi den** (vannmerke per
mikrofon, hver mikrofon leverer i rekkefølge). Det tåler ulik `latency_ms` og pakkevis levering fra
mobil. En mikrofon som ligger mer enn 300 ms sangtid bak den fremste, eller aldri har levert, regnes
som falt ut (`SING_ALONG_STALL_MS`), og bøttene venter ikke lenger på den. Rammer den leverer for
sent etterpå, kastes. I bøtta velges beste ramme (treff, så stemme, så aktiv note, så høyest volum),
slik at en dårlig mikrofon aldri trekker ned en god. Resten flushes ved `finish`. Poeng kommer
derfor opptil ca. 300 ms forsinket når en mikrofon henger.

`Pitch`-hendelser går ut per mikrofon (hver spiller ser sin egen kurve), mens `Score` og `LineRated`
sendes for hver spiller med samme verdier. `Finished` gir alle samme poeng og tittel.

## Konkurranse

Hver spiller har egen `Track` på sin egen stemme (`Lane.track_index`). I duett scores P1 og P2
uavhengig av hverandre.

## Poengformel

```
vekt(note)   = beats × (2 hvis gylden, 0 hvis fri, ellers 1)
notepoeng    = 9000 × Σ vekt × min(1, kreditt_ms / lengde_ms) / Σ vekt
linjebonus   = Σ over linjer: 1000 / antall_linjer × min(1, treff / 0,9)
poeng        = avrundet(notepoeng + linjebonus), maks 10 000
```

Linjebonus gis når linja er ferdig, notepoeng gis fortløpende.

## Åpne punkter

- Encores parser leser ikke `B <beat> <bpm>`-linjer (standard UltraStar for BPM-skifte). Den tar `#BPM:<beat> <bpm>` i hodet og
  skriver ut samme form. Testsangen `blandet-test` bruker Encores form. Standardformen gir «Unrecognized line» og
  feil timing etter skiftet. Trenger en patch i `encore-core/src/ultrastar/parser.rs` hvis `B`-linjer skal støttes.
- Allsang i en duettsang: alle må synge samme stemme (avvises ellers). Hvordan en allsang skal fordele P1/P2 mellom spillere er ikke avklart.
- `HostEvent::Score` sendes bare når poeng eller combo endres, ikke per ramme.
