## Nytt

Gränssnittet är omarbetat, så att det går fortare att mata in en byggnad och lättare att hitta.

- **Meny och flikar:** sidorna är ordnade under Byggnad, Bibliotek och Resultat. Varje zon har sex flikar,
  som syns även när du rullar.
- **Sök:** tryck Ctrl+K och skriv till exempel albedo, köldbrygga, skuggning eller golvvärme.
- **Nytt projekt:** börja med en villa, ett flerbostadshus eller ett kontor. Installationer och
  driftfall följer med, och måtten fyller du i själv.
- **Inmatning:** kopiera rader, skriv riktningen som SO och en yta som 2*1,4. Fönster följer sin vägg när
  du vrider den. Enter och piltangenterna flyttar mellan raderna.
- **Fel** visas vid fältet, med en länk dit. Resultat från före felet tonas ned, och rapporten kan inte
  skapas förrän felet är rättat.
- **Att kontrollera** påpekar även köldbryggor utan värde, priser på noll och lokaler som har laster för
  en bostad.
- **Värmeförluster** är en ny resultatsida som visar hur stor del varje yta, fönster och köldbrygga står
  för. Nyckeltalen jämförs med projektet som det var när du öppnade eller sparade det.
- **Rapporten** börjar med en sammanfattning av krav och nyckeltal.

**Resultaten är desamma som i 0.3.0.** Projekt från äldre versioner går att öppna. En köldbrygga med
längden 0 räknas nu som inte ifylld, så ange längden eller ta bort raden.

## Starta

- På **Windows** packar du upp `dygn-windows-x86_64.zip` och startar `dygn.exe`.
  Dygn kräver Windows 10 eller senare. Programmet är osignerat, så Windows kan visa rutan
  *Windows skyddade datorn* vid första start. Välj **Mer info** och sedan **Kör ändå**.
- På **Linux** packar du upp `dygn-linux-x86_64.tar.gz` och startar `dygn`.
  Grafikdrivrutinen behöver stöd för Vulkan.

`LÄSMIG.md` innehåller anvisningar, testresultat och modellens begränsningar.
Kontrollsummorna för båda filerna finns i `SHA256SUMS.txt`.
