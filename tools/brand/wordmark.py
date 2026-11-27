import sys, json
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.boundsPen import BoundsPen
import uharfbuzz as hb

src, out_ttf, text, track = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4])
f = TTFont(src)
print("axes", [(a.axisTag, a.minValue, a.defaultValue, a.maxValue) for a in f["fvar"].axes], file=sys.stderr)
inst = instantiateVariableFont(f, {"wght": 800, "opsz": 96, "wdth": 100})
inst.save(out_ttf)
upem = inst["head"].unitsPerEm
blob = hb.Blob.from_file_path(out_ttf)
face = hb.Face(blob); font = hb.Font(face)
buf = hb.Buffer(); buf.add_str(text); buf.guess_segment_properties()
hb.shape(font, buf, {"kern": True, "liga": True})
gs = inst.getGlyphSet(); order = inst.getGlyphOrder()
x = 0; paths = []
bp = BoundsPen(gs)
for info, pos in zip(buf.glyph_infos, buf.glyph_positions):
    name = order[info.codepoint]
    pen = SVGPathPen(gs)
    tp = TransformPen(pen, (1, 0, 0, -1, x + pos.x_offset, -pos.y_offset))
    gs[name].draw(tp)
    bpen = TransformPen(bp, (1, 0, 0, -1, x + pos.x_offset, -pos.y_offset)); gs[name].draw(bpen)
    d = pen.getCommands()
    if d: paths.append(d)
    x += pos.x_advance + track * upem
xmin, ymin, xmax, ymax = bp.bounds
print(json.dumps({"upem": upem, "bounds": [xmin, ymin, xmax, ymax], "d": " ".join(paths), "capHeight": getattr(inst["OS/2"], "sCapHeight", None)}))
