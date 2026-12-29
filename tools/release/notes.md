## Nytt

- **Zoner:** värme genom väggar och bjälklag mellan zoner, luft som leds från en zon till en annan och
  mått från ritningarna som summeras till ytor.
- **Ventilation och fukt:** återluft, luftflöde som ökar när rummet blir varmt, luftfuktighet, kondens i
  kylan och befuktning.
- **Installationer:** flera värmepumper, borrhål, golvvärme, frikyla, solceller åt flera håll och
  batteri. Kylmaskinens köldfaktor kan följa vädret.
- **Köldbryggor:** rita en detalj och få dess Ψ- eller χ-värde enligt SS-EN ISO 10211.
- **Komfort och kostnad:** andel missnöjda (PPD), solvärmelast enligt Miljöbyggnad 4.0 och årets
  energikostnad.
- **Verkliga år:** hämta SMHI:s väder för ett år från 2020 och jämför med uppmätt energi.
- **Rapporten** visar alla indata som resultatet bygger på, precis som du skrev dem.

**Resultat skiljer sig från 0.2.0.** Öppna och kontrollera äldre projekt innan du använder dem.

- Solstrålningen i typåren är rättad mot SMHI:s solstationer. Värmebehovet ändras oftast med omkring 4 %
  och som mest med knappt 10 %.
- E-tal och Pel ändras något för byggnader där en del är industri, lantbruk eller andakt.
- BFS 2026:9 nämner inte befuktning. Dygn räknar den som en del av ventilationen, så el till
  ångbefuktare ingår i E-talet men inte i Pel.

Ett projekt som har sparats i den här versionen kan inte öppnas i 0.2.0.

## Starta

- På **Windows** packar du upp `dygn-windows-x86_64.zip` och startar `dygn.exe`.
  Dygn kräver Windows 10 eller senare. Programmet är osignerat, så Windows kan visa rutan
  *Windows skyddade datorn* vid första start. Välj **Mer info** och sedan **Kör ändå**.
- På **Linux** packar du upp `dygn-linux-x86_64.tar.gz` och startar `dygn`.
  Grafikdrivrutinen behöver stöd för Vulkan.

`LÄSMIG.md` innehåller anvisningar, testresultat och modellens begränsningar.
Kontrollsummorna för båda filerna finns i `SHA256SUMS.txt`.
