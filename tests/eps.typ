#import "../lib.typ": panfig

#let src = read("fixtures/peak.eps")
#let data = bytes(src)
// a binary DOS header points past the preview directory to the PostScript section.
#let dos = (bytes((197, 208, 211, 198)) + (30).to-bytes(size: 4)
  + data.len().to-bytes(size: 4) + bytes((0,) * 16 + (255, 255)) + data)
#context {
  let size = (width: 120pt, height: 60pt)
  for input in ("fixtures/peak.eps", path("fixtures/peak.eps"), src, data, dos, raw(src, lang: "eps")) {
    assert.eq(measure(panfig(input)), size)
  }
  assert.eq(measure(panfig(data, format: "eps", width: 60pt)), (width: 60pt, height: 30pt))
  assert.eq(measure(panfig(data, width: 60pt, height: 50pt, fit: "contain")),
    (width: 60pt, height: 50pt))
  // EPS without showpage can declare its bounds after the drawing.
  let trailer = src.replace("-10 20 110 80", "(atend)").replace("showpage", "%%Trailer" + "\n%%BoundingBox: -10 20 110 80")
  assert.eq(measure(panfig(trailer)), size)

  let linked = panfig.with(resolve: p => path("fixtures/" + p))
  let stamp = "\\pgftext[left,bottom]{\\includegraphics[width=40bp]{peak.eps}}"
  let picture(body) = "\\begin{pgfpicture}" + body + "\\end{pgfpicture}"
  // exercise the native PGF reader and the bundled TeX driver with the same file.
  for prefix in ("", "\\relax ") {
    let actual = measure(linked(prefix + picture(stamp)))
    assert(calc.abs(actual.width - 40pt) < 0.01pt)
    assert(calc.abs(actual.height - 20pt) < 0.01pt)
  }
  let clip = "\\pgfpathcircle{\\pgfqpoint{10bp}{10bp}}{5bp}\\pgfusepath{clip}"
  assert.eq(measure(linked(picture(clip + stamp))), (width: 10pt, height: 10pt))
}

// standard encodings and gnuplot's named symbols must reach native show rules.
#show "−": it => { metadata("minus"); it }
#show "1": it => { metadata("digit"); it }
#show "<&>": it => { metadata("escaped"); it }
#show "α": it => { metadata("alpha"); it }
#show "≤": it => { metadata("relation"); it }
#show "π": it => { metadata("pi"); it }
#show "γδ": it => { metadata("symbol"); it }
#show "✓": it => { metadata("dingbat"); it }
#panfig(```eps
%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 0 0 140 20
/Helvetica 12 selectfont 0 5 moveto
gsave 6 array currentmatrix nulldevice setmatrix (1) show grestore
/minus glyphshow /one glyphshow (<&>) show
/uni03B1 glyphshow /uni2264 glyphshow /uni03C0 glyphshow
/Symbol findfont [12 0 2 12 0 0] makefont setfont (gd) show
/ZapfDingbats 12 selectfont <33> show
```)

// a multi-glyph label must be replaceable between the two geometry layers.
#show "peak": it => { metadata("label"); it }
#show image: it => { metadata("vector"); it }
#panfig("fixtures/peak.eps")
#for prefix in ("", "\\relax ") {
  let stamp = "\\pgftext[left,bottom]{\\includegraphics[width=40bp]{peak.eps}}"
  panfig(prefix + "\\begin{pgfpicture}" + stamp + "\\end{pgfpicture}",
    resolve: p => path("fixtures/" + p))
}
#context assert.eq(query(metadata).map(it => it.value),
  ("minus", "digit", "escaped", "alpha", "relation", "pi", "symbol", "dingbat")
    + ("vector", "label", "vector") * 3)
