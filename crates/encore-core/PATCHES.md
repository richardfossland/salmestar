# Endringer i forhold til Encore

Kopiert fra commit i `UPSTREAM`. Før hver endring her, så vi kan hente oppdateringer senere.

| Dato | Fil | Endring | Hvorfor |
| --- | --- | --- | --- |
| 2026-12-19 | `Cargo.toml` | Workspace-felter byttet med faste verdier | Står alene i SalmeStars workspace |
| 2026-12-19 | `src/ultrastar/parser.rs` | Leser `B beat bpm`-linjer i notedelen (relativ i `#RELATIVE`-modus), med tester i `b_line_tests` | Standard UltraStar-tempobytte ble ignorert, så ekte filer fra Yass fikk feil timing |
