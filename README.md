# Dygn

Dygn beräknar en byggnads energibalans för varje timme under ett typår. Programmet visar
värmebehov, kylbehov och köpt energi samt jämför E-tal, Um och Pel med kraven i BFS 2026:9.

[Ladda ner Dygn för Windows eller Linux](https://github.com/ericnorman98/dygn/releases/latest)
· [Se filmen om exempelvillan](https://ericnorman98.github.io/dygn/#film)

## Starta Dygn

Packa upp filen och starta `dygn.exe` på Windows eller `dygn` på Linux.

- **Windows 10 eller senare, 64 bitar.** Programmet är osignerat, så Windows kan visa rutan
  *Windows skyddade datorn* vid första start. Välj **Mer info** och sedan **Kör ändå**. På en dator
  som företaget sköter kan IT-avdelningen behöva godkänna programmet först.
- **Linux, 64 bitar.** Grafikdrivrutinen behöver stöd för Vulkan.

Dygn öppnar en exempelvilla på 160 m² i Göteborg när du startar programmet. Under
**Arkiv → Nytt projekt** väljer du villa, flerbostadshus, kontor eller exempelvillan. Spara ditt projekt med **Arkiv → Spara som**. Om Dygn eller datorn stängs
av innan du har sparat får du frågan om du vill öppna en kopia av arbetet nästa gång.

## Projekt och resultat

1. Välj kommun under **Projekt och plats**. Kommunen bestämmer den geografiska justeringsfaktorn
   och dimensionerande vinterutetemperatur. Dygn väljer närmaste klimatort för väderdata, och du
   kan byta den.
2. Ange material och skikttjocklekar under **Byggdelar**. Under **Fönstertyper** anger du
   U-värde, g-värde, glasandel och eventuella solskydd. Under **Skuggning** beskriver du taksprång,
   balkonger, sidoskärmar och grannhus, och väljer sedan skuggningen för fönstren i zonen.
3. Rita detaljer under **Köldbryggsdetaljer** om du vill beräkna deras Ψ- eller χ-värden. Annars skriver du
   in värdena i zonen.
4. Ange börvärden, andel av fullt luftflöde, internlaster och fukttillskott under **Driftfall**. Där
   kan du också låta Dygn bedöma komforten. Under **Luftbehandling** anger du fläktarnas SFP och
   ställer in värmeåtervinning, återluft och tilluftsbatterier.
5. Lägg in ytor, fönster, dörrar och köldbryggor under **Zoner**. Skriv ytorna direkt eller låt Dygn
   summera mått från ritningarna. Ange till- och frånluftsflöden och välj aggregat och ordinarie
   driftfall för varje zon. En yta mot en annan zon läggs in i den ena av dem. Ange avvikande tider
   efter datum, veckodag och klockslag. Typåret börjar en måndag och har 365 dagar. Dela tider som
   passerar midnatt i två rader med rätt datum och veckodagar.
6. Välj system för värme, tappvarmvatten, kyla, solel och batteri under **Installationer**.
7. Ange energipriser under **Projekt och plats** om du vill se årets energikostnad.

Nyckeltalen uppdateras när du ändrar indata. **Energibalans** visar tillförd och avgiven värme
samt köpt energi och energikostnad. **Värmeförluster** visar hur mycket varje yta, fönster och
köldbrygga släpper igenom. **Energiflöden** visar månads- och årsvärden i kWh eller MWh.
**Temperatur och effekt** visar också luftfuktighet, andel missnöjda (PPD) och solvärmelast. Årsvyn
visar dygnsmedelvärden. Välj en månad för att se timvärden för en zon. Under
**Att kontrollera** pekar Dygn ut indata som är tillåtna men ovanliga, till exempel en byggnad utan tak.

- **Arkiv → Skapa rapport** sparar en HTML-fil med resultat, indata och antaganden. Skriv ut rapporten eller spara den som PDF i webbläsaren.
- **Arkiv → Exportera timvärden** sparar en CSV-fil med en rad per timme och kolumner för varje zon.
  Månad, dag och timme har var sin kolumn. Tiden anges i normaltid. Filen kan öppnas i Excel med semikolon som fältavgränsare och komma
  som decimaltecken.

## Beräkningsmodell

- Värmelagring i väggar, bjälklag och mark samt luftläckning till följd av vind och
  temperaturskillnader. Värme leds genom väggar och bjälklag mellan zonerna.
- Köldbryggor med angivna värden eller beräknade i två eller tre dimensioner enligt SS-EN ISO 10211.
- Solinstrålning genom fönster med hänsyn till riktning, lutning, markreflektion och solskydd.
- Skuggning av fönster från taksprång, balkonger, nischer, sidoskärmar och hinder i olika riktningar.
  Den solbelysta delen av fönstret räknas ut för varje timme, liksom hur mycket av himlen och marken
  som skyms.
- Ventilation med värmeåtervinning, återluft, värme- och kylbatterier, flöde som följer
  rumstemperaturen, valda luftvägar mellan zoner samt vädring genom fönster.
- Luftfuktighet, kondens i kylan och befuktning.
- Golvvärme och andra rör eller kablar i ett skikt, med den extra värmeförlust som de ger. Mellan två
  zoner styrs värmen av den zon som får mest av den.
- Flera värmepumper, borrhål vars temperatur följer uttaget, panna, fjärrvärme, kylmaskin vars
  köldfaktor kan följa vädret, frikyla, fjärrkyla, solfångare med ackumulatortank, solceller åt flera
  håll och batteri.
- Andel missnöjda med inneklimatet (PPD) enligt SS-EN ISO 7730 och solvärmelast enligt den förenklade
  metoden i Miljöbyggnad 4.0.
- Energikostnad med energiavgift, effektavgift, fast avgift och såld el.

### Begränsningar

- Luft som en zon saknar utöver de luftvägar du anger tas i första hand från zoner med överskott, utan
  hänsyn till var i byggnaden de ligger. Luftvägarna har samma flöde dygnet runt.
- Väggar och möbler lagrar ingen fukt, så luftfuktigheten varierar något mer än i verkligheten.
- Fläktarnas SFP är lika vid alla luftflöden.
- Rumsvärme utöver golvvärme tillförs luften. Termostaten styr efter lufttemperaturen.
- Alla borrhål tar lika mycket värme. Åren före beräkningsåret antas vara likadana.
- Batteriet laddas bara med solel. Det köper inte el när den är billig.
- Solvärmelasten gäller hela zonen. För Miljöbyggnad behöver varje bedömt rum vara en egen zon.
- Solvärmen som träffar rummets ytor fördelas jämnt över dem.
- Skuggningen gäller fönster. Väggar, solceller och solfångare räknas som oskuggade. Ljus som
  reflekteras från det som skuggar räknas inte med, och en sidoskärm antas vara lika hög som väggen.
- Mark räknas som platta på mark. En källarvägg mot jord räknas därför inte rätt.
- En luftvärmepump har ingen lägsta arbetstemperatur, och solfångarens tank har inga värmeförluster.
- Reglerförluster i värmesystemet ingår inte.

### Krav enligt BFS 2026:9

Dygn jämför energiprestandatal (E-tal), genomsnittligt U-värde (Um) och specifik eleffekt (Pel)
med gränsvärdena för vald kravnivå och visar om fossila bränslen förbränns på plats. Nivån sparas med
projektet. Projektfiler från äldre versioner kan öppnas, men en fil som har sparats i en ny version
kan inte öppnas i en äldre. Välj kravnivå under **Krav enligt BFS 2026:9** om filen saknar den.
Dygn visar vad som behöver rättas om filen har värden som inte går att räkna med.

- Energibalansen och timvärdena följer projektets driftfall och effektgränser. Rapporten visar
  hur många timmar lufttemperaturen underskrider värmebörvärdet eller överskrider kylbörvärdet
  i varje zon. Räkna med värme- och kylbatterier utöver rummets effektgränser.
- Vid normalt brukande beräknas behovet för att hålla börvärdena utan rummens effektgränser.
  Uteluftsflödet och andelen återluft är konstanta med bibehållen fördelning mellan till- och
  frånluft. Fukttillskottet från brukarna antas vara 2 g/h per m².
  Den fasta belysningen i allmänna utrymmen följer driftfallen. Övrig internlast fördelas jämnt över året så att
  medelvärdet av den totala internlasten motsvarar byggnadskategorins värde.
- Vid normalt brukande öppnas fönster över 24 °C. I energibalansen styr driftfallen vädringen.
  Den begränsas till 4 luftomsättningar per timme. Om kylbörvärdet
  ligger under vädringsgränsen öppnas fönstren först när kyleffekten inte räcker till. Vid samma
  temperatur används vädring först.
- Vid normalt brukande höjs gränser för kyla och vädring som ligger under kategorins värmebörvärde
  till värmebörvärdet, till exempel vid nattkyla.
- När kategorin saknar ett kylbörvärde används projektets egna kylbörvärden. Om en zon utan
  kylkälla överskrider kategorins kylbörvärde vid normalt brukande visar Dygn antalet timmar och
  avvaktar med E-talet tills det finns underlag för att uppskatta komfortkylan. Um och Pel visas ändå.
- BFS 2026:9 nämner inte befuktning. Dygn räknar den som en del av ventilationen, så el till
  ångbefuktare ingår i E-talet men inte i Pel. Värme från värmesystemet till vattenbefuktare ingår i
  båda.
- Solel som ett batteri flyttar till en senare timme räknas som använd i byggnaden på samma sätt som
  solel som används direkt.
- Uteluft och varmvatten vid normalt brukande kan minskas för energieffektiva installationer
  (1 kap. 10 och 17 §§). Avdragen och motiveringen skrivs ut i rapporten.
- Industri, lantbruk och andakt räknas med i Um men inte i E-tal och Pel. Zoner som värms till högst
  10 °C ingår inte i Atemp och behöver räknas i ett eget projekt.
- För en befintlig byggnad finns gränsvärde bara för E-talet. Den del som ändras ska klara kraven i
  3 kap., och det kontrollerar inte Dygn.
- Pel beräknas zonvis vid DVUT med medeleffekt för tappvarmvatten och internlast, en tjugondel
  av läckningen vid 50 Pa samt hänsyn till värmeväxlarens lägsta avluftstemperatur.
  En frånluftsvärmepump får endast tillgodoräkna sig värme som återstår efter växlaren.

Kontrollera att rätt delar av byggnaden omfattas av [BFS 2026:9](https://rinfo.boverket.se/BFS2026-9/pdf/BFS2026-9.pdf)
och att antagandena passar projektet. Dygn avstår från kravjämförelsen vid Atemp under 50 m².
Övriga undantag, anpassningar, krav på installationernas funktion och dimensionerande effekter
behöver bedömas separat.

## Testresultat enligt ASHRAE 140-2020

Jämförelsen omfattar åtta testfall för ett rum i Denver. Tabellen visar årsbehov i MWh.
Referensintervallen går från lägsta till högsta resultat för standardens sex referensprogram.

| Fall och fönsterplacering | Värme | Referensintervall | Kyla | Referensintervall |
| --- | ---: | ---: | ---: | ---: |
| 600, lätt stomme, söder | 4,04 | 3,99–4,50 | 5,65 | 5,43–6,16 |
| 610, som 600 med utsprång ovanför | 4,13 | 4,07–4,59 | **4,10** | 4,12–4,38 |
| 620, lätt stomme, öster och väster | 4,27 | 4,09–4,72 | 3,93 | 3,84–4,40 |
| 630, som 620 med utsprång och sidoskärmar | 4,77 | 4,36–5,14 | **2,54** | 2,57–3,07 |
| 900, tung stomme, söder | 1,75 | 1,38–1,81 | **2,81** | 2,27–2,71 |
| 910, som 900 med utsprång ovanför | 2,03 | 1,65–2,16 | **1,65** | 1,19–1,49 |
| 920, tung stomme, öster och väster | 3,36 | 2,96–3,61 | 2,93 | 2,55–3,13 |
| 930, som 920 med utsprång och sidoskärmar | 4,20 | 3,52–4,38 | 1,89 | 1,65–2,16 |

Kylbehovet ligger utanför referensintervallet i fyra fall: cirka 3 % över i fall 900, 11 % över i fall 910,
0,4 % under i fall 610 och 1 % under i fall 630. Övriga värden ligger inom sina intervall. Hur mycket
skuggningen ändrar värme- och kylbehovet ligger inom referensprogrammens spridning i alla fyra fallen med
skuggning. I fall 610 och 910 antas utsprånget nå 0,5 m förbi varje fönster, som i den öppna modellen från
[Lawrence Berkeley National Laboratory](https://simulationresearch.lbl.gov/modelica/releases/v8.1.1/help/Buildings_ThermalZones_Detailed_Validation_BESTEST_Cases6xx.html).
Måttet har inte kontrollerats mot standarden, och ett längre utsprång sänker kylbehovet.
Övriga fall i standarden har inte testats. Jämför resultaten med ett känt projekt innan du använder
dem i projekteringen.

## Klimatdata

Dygn innehåller typår för 44 svenska orter, varav tio i Västmanland. Dygn väljer den ort som ligger
närmast kommunen. Under **Redigera → Välj klimatfil** kan du läsa in egna väderdata som EPW-fil eller i
samma CSV-format som Dygns egna klimatfiler. Filen ska innehålla ett helt år i timordning. Vid skottår
tar Dygn bort den 29 februari. Saknade mätvärden för temperatur, vind eller den solstrålning som används
måste åtgärdas före beräkningen. Luftfuktighet behövs bara för befuktning, kondens i kylan och bedömning
av komforten. Kravkontrollen godtar en klimatfil för en plats i Sverige, men inte ett verkligt år.

### Verkliga år

**Redigera → Hämta väder för ett verkligt år** hämtar SMHI:s öppna data för kommunen och sparar dem som en
klimatfil. Då kan du jämföra beräkningen med uppmätt energianvändning. Åren börjar 2020, eftersom
solstrålningen i STRÅNG avviker mer från SMHI:s mätningar tidigare år. Till skillnad från typåren rättas
den inte mot solstationerna. Under 2020–2025 avviker årets solstrålning oftast med mindre än 5 % från den
uppmätta, men i Kiruna är den upp till 12 % för låg. Timmar utan solstrålning får medelvärdet av samma
tid dygnen intill. Saknar stationen ett värde i högst sex timmar fylls det med timmarna intill. Rapporten
visar hur många timmar det gäller. Dygn använder nätet bara när du hämtar ett år.

### Typår

Typåren bygger på SMHI:s stationsobservationer och solstrålning från modellen STRÅNG för perioden
2006–2025, i Västmanland utom Sala 2010–2025. För varje kalendermånad väljs en representativ månad
utifrån temperatur, solstrålning och vind. Luftfuktigheten för samma månad beräknas ur daggpunkten vid
närmaste station som har mätt den. Luckor på högst sex timmar fylls med timmarna intill. SMHI:s öppna
data har licensen
[Creative Commons Erkännande 4.0](https://creativecommons.org/licenses/by/4.0/).

I Västmanland mäter SMHI temperaturen varje timme bara i Sala. I Västerås mäts den morgon och kväll.
För de timmar och orter som saknar mätning beräknas temperaturen från stationerna runt om med hänsyn
till höjden över havet. När en station i taget döljs och beräknas på samma sätt avviker årets
gradtimmar för uppvärmning med högst 2,4 % och medeltemperaturen med högst 0,35 °C.

STRÅNG avviker olika mycket från SMHI:s mätningar olika år, till exempel 18 % för lågt i Lund 2010 och 23 %
för högt 2017. Därför rättas varje månad mot de 14 solstationer som mäter i låglandet, innan den
representativa månaden väljs. Närmare stationer väger tyngre. Klara timmar ändras inte, utan det är
molnigheten som justeras. När en station i taget döljs och rättas med de andra minskar felet för ett
enskilt år från typiskt 6,7 % till 4,3 %. På de 14 orter som har en solstation inom 50 km avviker
typårets solstrålning med i medeltal 1,5 % från den uppmätta, och som mest med 4 % i Malmö.

### Dimensionerande vinterutetemperatur

Dimensionerande vinterutetemperatur (DVUT) hämtas för kommunen ur [Boverkets och SMHI:s öppna data för
1991–2020](https://www.boverket.se/sv/om-boverket/oppna-data/dvut-1991-2020/). Värdena för 1–30 dygn i
varje kommuns centralort finns i `crates/dygn-core/data/dvut.csv`. Pel använder tidskonstanten avrundad
till närmaste dygn inom intervallet. Värmekurvan använder ett dygn.

## Licens

Dygn har [MIT-licens](https://github.com/ericnorman98/dygn/blob/main/LICENSE). Klimatfilerna följer
SMHI:s licens [Creative Commons Erkännande 4.0](https://creativecommons.org/licenses/by/4.0/), och
DVUT kommer från Boverkets och SMHI:s öppna data. Bibliotekens licenser finns i `LICENSER.html` i det
nedladdade paketet.

## Bygg från källkod

Installera [Rust](https://rustup.rs) och kör `cargo run --release -p dygn-app` i projektkatalogen.
Kör `cargo run --release -p climate-builder` för att återskapa klimatfilerna från SMHI:s data.
