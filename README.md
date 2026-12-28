# Dygn

Dygn beräknar en byggnads energibalans för varje timme under ett typår. Programmet visar
värmebehov, kylbehov och köpt energi samt jämför E-tal, Um och Pel med kraven i BFS 2026:9.

[Ladda ner Dygn för Windows eller Linux](https://github.com/ericnorman98/dygn/releases/latest)
· [Se filmen om exempelvillan](https://ericnorman98.github.io/dygn/#film)

## Starta Dygn

Packa upp filen och starta `dygn.exe` på Windows eller `dygn` på Linux. Windows kan visa en varning
vid första start eftersom programmet är osignerat. Linux kräver en grafikdrivrutin med stöd för Vulkan.

Dygn öppnar en exempelvilla på 160 m² i Göteborg när du startar programmet eller väljer
**Arkiv → Nytt projekt**. Spara ditt projekt med **Arkiv → Spara som**.

## Projekt och resultat

1. Välj klimatort och kommun under **Projekt och plats**. Klimatorten styr väderdata och kommunen
   bestämmer den geografiska justeringsfaktorn.
2. Ange material och skikttjocklekar under **Byggdelar**. Under **Fönstertyper** anger du
   U-värde, g-värde, glasandel och eventuella solskydd.
3. Ange börvärden, andel av fullt luftflöde och internlaster under **Driftfall**. Under
   **Luftbehandling** anger du fläktarnas SFP och ställer in värmeåtervinning och tilluftsbatterier.
4. Lägg in ytor, fönster, dörrar och köldbryggor under **Zoner**. Ange till- och frånluftsflöden
   och välj aggregat och ordinarie driftfall för varje zon. Ange avvikande tider efter datum,
   veckodag och klockslag. Typåret börjar en måndag och har 365 dagar. Dela tider som passerar
   midnatt i två rader med rätt datum och veckodagar.
5. Välj system för värme, tappvarmvatten, kyla och solel under **Installationer**.

Nyckeltalen uppdateras när du ändrar indata. **Energibalans** visar tillförd och avgiven värme
samt köpt energi. **Energiflöden** visar månads- och årsvärden i kWh. Under **Temperatur och effekt**
visar årsvyn dygnsmedelvärden. Välj en månad för att se timvärden för en zon.

- **Arkiv → Skapa rapport** sparar en HTML-fil. Skriv ut rapporten eller spara den som PDF i webbläsaren.
- **Arkiv → Exportera timvärden** sparar en CSV-fil med en rad per timme och kolumner för varje zon.
  Tiden anges i normaltid. Filen kan öppnas i Excel med semikolon som fältavgränsare och komma
  som decimaltecken.

## Beräkningsmodell

- Värmelagring i väggar, bjälklag och mark, förluster genom köldbryggor samt luftläckning till följd
  av vind och temperaturskillnader.
- Solinstrålning genom fönster med hänsyn till solskydd och skymmande hinder.
- Ventilation med värmeåtervinning, värme- och kylbatterier samt vädring genom fönster.
- Värmepump, panna, fjärrvärme, kylmaskin, fjärrkyla, solfångare med ackumulatortank och solceller.

### Begränsningar

- Zonerna utbyter ingen värme med varandra.
- Fukt och kylbehov för avfuktning ingår inte.
- Golvvärme behandlas som annan rumsvärme, utan extra värmeförlust till marken.
- Rumsvärmen tillförs luften. Termostaten styr efter lufttemperaturen.
- Solvärmen som träffar rummets ytor fördelas jämnt över dem.

### Krav enligt BFS 2026:9

Dygn jämför energiprestandatal (E-tal), genomsnittligt U-värde (Um) och specifik eleffekt (Pel)
med gränsvärdena för vald kravnivå. Nivån sparas med projektet. Äldre projektfiler kan öppnas.
Välj kravnivå under **Krav enligt BFS 2026:9** om filen saknar den. Dygn visar vad som behöver rättas
om filen har drifttider över midnatt, kyla utan kylkälla, en zon utan ytor eller en elpanna eller
fjärrvärme med verkningsgrad över 100 %.

- Energibalansen och timvärdena följer projektets driftfall och effektgränser. Rapporten visar
  hur många timmar lufttemperaturen underskrider värmebörvärdet eller överskrider kylbörvärdet
  i varje zon. Räkna med värme- och kylbatterier utöver rummets effektgränser.
- Vid normalt brukande beräknas behovet för att hålla börvärdena utan rummens effektgränser.
  Uteluftsflödet är konstant med bibehållen fördelning mellan till- och frånluft.
  Fastighetselen i zonen följer driftfallen. Övrig internlast fördelas jämnt över året så att
  medelvärdet av den totala internlasten motsvarar byggnadskategorins värde.
- Driftfallen styr vädringen, som begränsas till 4 luftomsättningar per timme. Om kylbörvärdet
  ligger under vädringsgränsen öppnas fönstren först när kyleffekten inte räcker till. Vid samma
  temperatur används vädring först.
- Vid normalt brukande höjs gränser för kyla och vädring som ligger under kategorins värmebörvärde
  till värmebörvärdet, till exempel vid nattkyla.
- När kategorin saknar ett kylbörvärde används projektets egna kylbörvärden. Om en zon utan
  kylkälla överskrider kategorins kylbörvärde vid normalt brukande visar Dygn antalet timmar och
  avvaktar med kravjämförelsen tills det finns underlag för att uppskatta komfortkylan.
- Pel beräknas zonvis vid DVUT med medeleffekt för tappvarmvatten och internlast, en tjugondel
  av läckningen vid 50 Pa samt hänsyn till värmeväxlarens lägsta avluftstemperatur.
  En frånluftsvärmepump får endast tillgodoräkna sig värme som återstår efter växlaren.

Kontrollera att rätt delar av byggnaden omfattas av [BFS 2026:9](https://rinfo.boverket.se/BFS2026-9/pdf/BFS2026-9.pdf)
och att antagandena passar projektet. Dygn avstår från kravjämförelsen vid Atemp under 50 m².
Övriga undantag, anpassningar, krav på installationernas funktion och dimensionerande effekter
behöver bedömas separat.

## Testresultat enligt ASHRAE 140-2020

Jämförelsen omfattar fyra testfall för ett rum i Denver. Tabellen visar årsbehov i MWh.
Referensintervallen går från lägsta till högsta resultat för standardens sex referensprogram.

| Fall och fönsterplacering | Värme | Referensintervall | Kyla | Referensintervall |
| --- | ---: | ---: | ---: | ---: |
| 600, lätt stomme, söder | 4,13 | 3,99–4,50 | 5,63 | 5,43–6,16 |
| 620, lätt stomme, öster och väster | 4,37 | 4,09–4,72 | 3,92 | 3,84–4,40 |
| 900, tung stomme, söder | **1,84** | 1,38–1,81 | **2,79** | 2,27–2,71 |
| 920, tung stomme, öster och väster | 3,46 | 2,96–3,61 | 2,92 | 2,55–3,13 |

I fall 900 ligger värmebehovet cirka 1 % över referensintervallet och kylbehovet cirka 3 % över.
Övriga fall i standarden har inte testats. Jämför resultaten med ett känt projekt innan du använder
dem i projekteringen.

## Klimatdata

Dygn innehåller typår för 16 svenska orter. Under **Redigera → Välj klimatfil (EPW)** kan du
läsa in egna väderdata för energibalansen. Filen ska innehålla ett helt år i timordning.
Vid skottår tar Dygn bort den 29 februari. Saknade mätvärden för temperatur, vind eller den
solstrålning som används måste åtgärdas före beräkningen. Kravkontrollen kräver en inbyggd
klimatort eftersom Dygn hämtar dimensionerande vinterutetemperatur därifrån.

Dimensionerande vinterutetemperatur (DVUT) hämtas ur [Boverkets och SMHI:s öppna data för
1991–2020](https://www.boverket.se/sv/om-boverket/oppna-data/dvut-1991-2020/).
I `crates/dygn-core/data/dvut.csv` finns värdena för 1–30 dygn för de 16 orterna med samma namn
som i klimatbiblioteket. Pel använder tidskonstanten avrundad till närmaste dygn inom intervallet.
Värmekurvan använder ett dygn. Kontrollera att orten är representativ för byggnadens läge.

Typåren bygger på SMHI:s stationsobservationer och solstrålning från modellen STRÅNG för perioden
2006–2025. För varje kalendermånad väljs en representativ månad utifrån temperatur, solstrålning
och vind. SMHI:s öppna data har licensen [Creative Commons Erkännande 4.0](https://creativecommons.org/licenses/by/4.0/).

Jämfört med uppmätt solstrålning ligger STRÅNG 8 % lägre i Kiruna och 7 % högre i Lund.
På sju andra platser är avvikelsen högst 3 %.

## Bygg från källkod

Installera [Rust](https://rustup.rs) och kör `cargo run --release -p dygn-app` i projektkatalogen.
Kör `cargo run --release -p climate-builder` för att återskapa klimatfilerna från SMHI:s data.
