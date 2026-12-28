# Dygn

Energiberäkning för byggnader, timme för timme under ett typår. Dygn räknar fram byggnadens
energibalans och jämför den med kraven i BFS 2026:9. Programmet är fristående och har ingen koppling
till andra beräkningsprogram eller deras företag.

**[Se filmen och ladda ner för Windows eller Linux](https://ericnorman98.github.io/dygn/)**

## Starta

Packa upp filen från [den senaste versionen](https://github.com/ericnorman98/dygn/releases/latest)
och starta `dygn.exe` på Windows eller `dygn` på Linux. Programmet är inte signerat, så Windows kan
varna första gången. På Linux behövs en drivrutin för Vulkan.

Vill du bygga det själv: installera [Rust](https://rustup.rs) och kör `cargo run --release`.

Dygn öppnas med en exempelvilla. Ändra den, eller spara den under ett nytt namn och börja där.

## Så är det upplagt

| Del | Innehåll |
| --- | --- |
| Till vänster | Projekt och plats, byggdelar, fönstertyper, driftfall, luftbehandling, zoner, installationer och resultat |
| I mitten | Den sida du har valt |
| Till höger | Nyckeltal och krav, som räknas om medan du skriver |

Rapporten sparas som en webbsida som du skriver ut eller sparar som PDF i webbläsaren. Timvärdena
sparas som en CSV-fil som Excel öppnar. Egna klimatfiler läses i formatet EPW.

## Vad beräkningen omfattar

- Värmelagring i väggar, bjälklag och mark, köldbryggor och luftläckning av vind och temperatur
- Sol genom fönster, solskydd och horisont
- Flera zoner med driftfall per dag, veckodag och timme
- Ventilation med återvinning och batterier, vädring genom fönster
- Värmepump, panna, fjärrvärme, kylmaskin, fjärrkyla, solfångare med tank och solceller
- E-tal, Um och Pel enligt BFS 2026:9

## Vad den inte omfattar

- Zonerna utbyter ingen värme med varandra.
- Fukt beräknas inte, inte heller den kyla som går åt till att avfukta luften.
- Golvvärme räknas som annan värme, utan extra förlust till marken.
- All värme går till luften, och termostaten känner av luftens temperatur.
- Solen sprids jämnt över rummets ytor.

## Hur säker den är

Dygn är provat mot fyra av fallen i den internationella standarden ASHRAE 140-2020, som jämför
energiprogram med varandra. Värdena är årets behov i MWh, och intervallet är spridningen mellan sex
etablerade program.

| Fall | Värme | Intervall | Kyla | Intervall |
| --- | --- | --- | --- | --- |
| 600, lätt, fönster i söder | 4,13 | 3,99–4,50 | 5,63 | 5,43–6,16 |
| 620, lätt, fönster i öster och väster | 4,37 | 4,09–4,72 | 3,93 | 3,84–4,40 |
| 900, tung, fönster i söder | **1,84** | 1,38–1,81 | **2,79** | 2,27–2,71 |
| 920, tung, fönster i öster och väster | 3,46 | 2,96–3,61 | 2,92 | 2,55–3,13 |

Fall 900 ligger alltså 1 % över intervallet för värme och 3 % över för kyla. Resten av standarden är
inte provad, och resultaten är inte jämförda med något annat svenskt beräkningsprogram. **Räkna några
kända projekt parallellt innan Dygn används i skarpt läge.**

### Tolkningar av BFS 2026:9

Kontrollera dem mot föreskriften innan resultatet lämnas till en myndighet:

- Pel räknas med tappvarmvattnets medeleffekt och med den normala internlasten.
- Luftläckningen i Pel uppskattas till en tjugondel av läckningen vid 50 Pa.
- Föreskriften nämner inte vädring. Projektets egen vädring används därför även i kravberäkningen.
- Vädringen är högst 4 luftomsättningar per timme. Det är ett antagande.

## Klimatdata

Klimatet för 16 orter bygger på öppna data från SMHI: väderstationernas observationer och
strålningsmodellen STRÅNG, 2006–2025. Data är bearbetade: varje månad kommer från det år som var mest
typiskt. SMHI:s öppna data har licensen Creative Commons Erkännande 4.0, så SMHI ska anges som källa
och bearbetningen framgå. Rapporten gör det.

STRÅNG är en modell. Jämfört med uppmätt sol ligger den mellan 8 % under (Kiruna) och 7 % över (Lund),
och inom 3 % på sju andra platser.

Så görs filerna om: `cargo run --release -p climate-builder`.
