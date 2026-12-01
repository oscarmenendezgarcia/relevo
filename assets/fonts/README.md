# The web page's font

`geist.woff2` is [Geist](https://github.com/vercel/geist-font) 1.800 (SIL Open Font License 1.1, `OFL.txt`), the one font of `relevo web` (docs/web.md). It is compiled into the binary and served at `/geist.woff2`.

It is cut down from `Geist[wght].ttf` of [google/fonts](https://github.com/google/fonts/tree/main/ofl/geist) (fontTools 4.64): one variable file, weights 400 to 700, Latin and Latin Extended (the ranges Google Fonts uses) and the arrows `U+2190-2199`, with the features `tnum` (tabular figures) and `case` kept, and the name table whole: it holds the copyright and the licence. fontTools needs `brotli` to write woff2.

```sh
fonttools varLib.instancer 'Geist[wght].ttf' wght=400:700 -o geist-400-700.ttf
pyftsubset geist-400-700.ttf --flavor=woff2 --output-file=geist.woff2 \
  --layout-features+=tnum,case --name-IDs='*' \
  --unicodes='U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD,U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C4,U+2113,U+2C60-2C7F,U+A720-A7FF,U+2190-2199'
```
