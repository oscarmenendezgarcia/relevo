# The web page's font

`geist.woff2` and `geist-italic.woff2` are [Geist](https://github.com/vercel/geist-font) 1.800 (SIL Open Font License 1.1, `OFL.txt`), the one font of `relevo web` (docs/web.md), and its italic. They are compiled into the binary and served at `/geist.woff2` and `/geist-italic.woff2`.

They are cut down from `Geist[wght].ttf` and `Geist-Italic[wght].ttf` of [google/fonts](https://github.com/google/fonts/tree/main/ofl/geist) (fontTools 4.64), each the same way: one variable file, weights 400 to 700, Latin-1, Latin Extended-A and Romanian's ș and ț (`U+0218-021B`): the letters of most European languages and the punctuation, euro and arrows a note may hold, without Vietnamese, IPA or the combining marks (a letter outside falls back to the system's font for that letter only), with the features `tnum` (tabular figures) and `case` kept, and the name table whole: it holds the copyright and the licence. fontTools needs `brotli` to write woff2. The italic is made by the same two commands, with `Geist-Italic[wght].ttf`, `geist-italic-400-700.ttf` and `geist-italic.woff2` in place of the roman's names.

```sh
fonttools varLib.instancer 'Geist[wght].ttf' wght=400:700 -o geist-400-700.ttf
pyftsubset geist-400-700.ttf --flavor=woff2 --output-file=geist.woff2 \
  --layout-features+=tnum,case --name-IDs='*' \
  --unicodes='U+0000-00FF,U+0100-017F,U+0192,U+0218-021B,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+2000-206F,U+20AC,U+2122,U+2190-2199,U+2212,U+2215,U+FEFF,U+FFFD'
```
