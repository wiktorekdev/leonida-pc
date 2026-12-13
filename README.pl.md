# Leonida PC — szybka instalacja

Wersja testowa do trybu fabularnego. Potrzebujesz zwykłego [LarpCity v1.3.1](https://github.com/larpcity/larp/releases/tag/v1.3.1), gry w wersji **Xbox 1.0.2.1** oraz własnego oryginalnego pliku moda `LeonidaLoader_v0.6.elf`. Instalator sprawdza LarpCity i ELF. Sprawdź wersję gry przed startem, bo inne wydania mogą się zawiesić. Zrób kopię zapisów.

1. Zamknij grę. Pobierz ZIP ze swojej platformy w sekcji **Assets** na [stronie wydania](https://github.com/wiktorekdev/leonida-pc/releases/tag/v0.6.0-preview.1).
2. Wypakuj instalator do folderu LarpCity obok katalogu `bin`. Obok instalatora połóż `LeonidaLoader_v0.6.elf`.
3. Na Windows uruchom `Install-Leonida.exe`. Na Linuksie otwórz terminal w tym folderze i wykonaj `chmod +x Install-Leonida && ./Install-Leonida`.
4. Uruchom grę jak zwykle. Po wczytaniu fabuły naciśnij **F4** lub **R3 + krzyżak w prawo**. Do nawigacji służą strzałki, Enter i Backspace.

Wystarczy standardowy mechanizm modów LarpCity. Instalator działa lokalnie i nie wymaga Pythona. Po instalacji możesz przenieść instalator i ELF poza katalog gry. Opcja `-check` sprawdza zgodność ośmiu plików i wymaga ponownego wskazania ELF, jeśli został przeniesiony.

Aby odinstalować lub wymienić starszą wersję, zamknij grę i przenieś `mods/leonida-v06.dll` oraz katalog `mods/leonida-v06/` poza LarpCity. Zachowaj podkatalog `data/` z ustawieniami. Jeśli menu się nie otwiera, sprawdź `mods/leonida-v06.log` oraz czy nie ustawiono `LARP_NO_MODS=1`.

Grę testowano pod Linuksem z Protonem i kartą NVIDIA. Instalator Windows sprawdzono w Wine dla paczek NVIDIA, AMD i Intel Arc. Działanie gry na Windows wymaga potwierdzenia. Kamera aligatora może zejść pod ziemię, własne radio jest wyłączone, a część funkcji wciąż może powodować błędy. [Pełny opis i ograniczenia](README.md)
