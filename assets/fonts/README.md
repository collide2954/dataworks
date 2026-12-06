# Bundled fonts

| File | Font | License |
|---|---|---|
| `Inter-*.ttf` | [Inter](https://github.com/rsms/inter) | SIL OFL 1.1 (`LICENSE-Inter.txt`) |
| `JetBrainsMono-Regular.ttf` | [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | SIL OFL 1.1 (`LICENSE-JetBrainsMono.txt`) |
| `lucide.ttf` | [Lucide](https://lucide.dev) icons | ISC (`LICENSE-Lucide.txt`) |

The Inter and JetBrains Mono files are unmodified except for their name
tables: the families are renamed **DataWorks Inter** and **DataWorks
JetBrains Mono**. Fonts are matched by family name, and a different version
of Inter or JetBrains Mono installed on the system would otherwise be picked
instead, changing how DataWorks looks (and breaking its pixel tests) from
one machine to the next. Neither font declares a Reserved Font Name, so the
renamed fonts remain under the SIL Open Font License 1.1.

`Inter-Italic.ttf` (Inter 4.000, used only for preview tab titles) is cut
down to Latin, Latin-1 and Latin Extended-A, general punctuation and a few
symbols, to keep the download small; other characters fall back to the
system's fonts.
