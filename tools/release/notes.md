## Nytt

Fönster kan nu skuggas av mer än en horisont.

- **Skuggning** är en ny lista i biblioteket. Där beskriver du taksprång, balkonger, nischer och
  sidoskärmar med mått, och grannhus, träd och berg med riktning och höjdvinkel. Flera fönster kan
  använda samma skuggning, och du väljer den i zonens tabell över fönster.
- **Beräkningen** tar för varje timme reda på hur stor del av fönstret som solen når, och räknar med att
  det som skuggar också skymmer en del av himlen och marken.
- **Rapporten** visar måtten på det som skuggar, och vilka fönster det gäller.
- **Testresultat:** fyra fall med skuggning ur ASHRAE 140 är tillagda. Hur mycket skuggningen ändrar
  värme- och kylbehovet ligger inom referensprogrammens spridning i alla fyra. Själva kylbehovet ligger
  utanför intervallet i tre av dem, som mest med 7 %. `LÄSMIG.md` har alla värden.

Skuggningen gäller fönster. Väggar, solceller och solfångare räknas som oskuggade.

**Utan skuggning är resultaten desamma som i 0.4.0.** Projekt från äldre versioner går att öppna, men ett
projekt som har sparats i 0.5.0 går inte att öppna i en äldre version.

## Starta

- På **Windows** packar du upp `dygn-windows-x86_64.zip` och startar `dygn.exe`.
  Dygn kräver Windows 10 eller senare. Programmet är osignerat, så Windows kan visa rutan
  *Windows skyddade datorn* vid första start. Välj **Mer info** och sedan **Kör ändå**.
- På **Linux** packar du upp `dygn-linux-x86_64.tar.gz` och startar `dygn`.
  Grafikdrivrutinen behöver stöd för Vulkan.

`LÄSMIG.md` innehåller anvisningar, testresultat och modellens begränsningar.
Kontrollsummorna för båda filerna finns i `SHA256SUMS.txt`.
