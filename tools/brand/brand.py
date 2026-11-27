import json, sys, os
wm = json.load(open(sys.argv[1])); B = sys.argv[2]
# WhatsApp-style greens. GREEN is the bright brand green (mark on dark, app icon mark);
# TEAL is the mark on light backgrounds; DEEP is for buttons/links with white text in the app.
GREEN="#25D366"; TEAL="#00A884"; DEEP="#008069"; INK="#111B21"; MIST="#F0F2F5"; NIGHT="#0B141A"; INK_D="#E9EDEF"
# App icon: a dark green tile with a green mark, never a white bubble on a green square,
# so it can't be confused with WhatsApp's own icon in a dock or taskbar.
TILE_TOP=os.environ.get("TILE_TOP", "#134A3F"); TILE_BOT=os.environ.get("TILE_BOT", "#0A231E"); ICON_MARK=os.environ.get("ICON_MARK", GREEN)
BUBBLE="M32 9 L54 24.5 V41 Q54 48 47 48 H27.5 L17 55.5 L18.8 48 H17 Q10 48 10 41 V24.5 Z"
ARROWS="M20.5 28.5 H42.5 M37.5 23.5 L42.5 28.5 L37.5 33.5 M43.5 38.5 H21.5 M26.5 33.5 L21.5 38.5 L26.5 43.5"
def mark_group(color, mid):
    # bubble with true cut-out arrows (mask), rounded by a same-color stroke
    return (f'<defs><mask id="{mid}" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">'
            f'<rect x="0" y="0" width="64" height="64" fill="#fff"/>'
            f'<path d="{ARROWS}" fill="none" stroke="#000" stroke-width="4.4" stroke-linecap="round" stroke-linejoin="round"/></mask></defs>'
            f'<g mask="url(#{mid})"><path d="{BUBBLE}" fill="{color}" stroke="{color}" stroke-width="4" stroke-linejoin="round"/></g>')
def write(name, body, vb, w, h, title):
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}" width="{w}" height="{h}" role="img" aria-label="{title}"><title>{title}</title>{body}</svg>\n'
    open(os.path.join(B, name), "w").write(svg)
# 1. marks (viewBox centred on the shape)
for suffix, col in [("", TEAL), ("-white", "#FFFFFF"), ("-black", INK), ("-dark", GREEN)]:
    write(f"logo/switchloft-mark{suffix}.svg", mark_group(col, "m"), "4 4.25 56 56", 256, 256, "Switchloft mark")
# 2. wordmark (font units, y already flipped)
x0, y0, x1, y1 = wm["bounds"]; pad = 0
vb_w = f"{x0:.1f} {y0:.1f} {x1-x0:.1f} {y1-y0:.1f}"
for suffix, col in [("", INK), ("-white", "#FFFFFF"), ("-dark", INK_D)]:
    write(f"logo/switchloft-wordmark{suffix}.svg", f'<path d="{wm["d"]}" fill="{col}"/>', vb_w, round((x1-x0)/6), round((y1-y0)/6), "Switchloft")
# 3. horizontal lockups: mark height = 1.25 x ascender, gap = 0.32 x mark
asc = -y0; k = asc*1.25/50.5; mark_w = 48*k; gap = 0.32*asc*1.25
mx = -8*k; my = (y0+y1)/2 - 32.25*k   # translate mark so its box centre aligns with text centre
tx = mark_w + gap - x0
total_w = mark_w + gap + (x1-x0); top = min(y0, my+7*k); bot = max(y1, my+57.5*k)
def lockup(mcol, tcol, mid):
    return (f'<g transform="translate({mx:.2f} {my:.2f}) scale({k:.4f})">{mark_group(mcol, mid)}</g>'
            f'<g transform="translate({tx:.2f} 0)"><path d="{wm["d"]}" fill="{tcol}"/></g>')
vb_l = f"0 {top:.1f} {total_w:.1f} {bot-top:.1f}"
write("logo/switchloft-logo.svg", lockup(TEAL, INK, "m"), vb_l, round(total_w/6), round((bot-top)/6), "Switchloft")
write("logo/switchloft-logo-dark.svg", lockup(GREEN, INK_D, "m"), vb_l, round(total_w/6), round((bot-top)/6), "Switchloft")
write("logo/switchloft-logo-white.svg", lockup("#FFFFFF", "#FFFFFF", "m"), vb_l, round(total_w/6), round((bot-top)/6), "Switchloft")
# 4. app icons
def icon_body(size_box, offset, radius, scale_frac, shadow=False):
    s = size_box*scale_frac/48.0
    cx = offset + size_box/2; cy = offset + size_box/2
    tr = f"translate({cx-32*s:.2f} {cy-32.25*s:.2f}) scale({s:.4f})"
    grad = (f'<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{TILE_TOP}"/><stop offset="1" stop-color="{TILE_BOT}"/></linearGradient>')
    filt = ('<filter id="sh" x="-10%" y="-10%" width="120%" height="130%"><feDropShadow dx="0" dy="10" stdDeviation="10" flood-color="#000" flood-opacity=".28"/></filter>') if shadow else ""
    rect = f'<rect x="{offset}" y="{offset}" width="{size_box}" height="{size_box}" rx="{radius}" fill="url(#g)"' + (' filter="url(#sh)"' if shadow else "") + '/>'
    return f'<defs>{grad}{filt}</defs>{rect}<g transform="{tr}">{mark_group(ICON_MARK, "mi")}</g>'
write("icon/switchloft-icon.svg", icon_body(1024, 0, 230, 0.56), "0 0 1024 1024", 1024, 1024, "Switchloft app icon")
write("icon/switchloft-icon-macos.svg", icon_body(824, 100, 185, 0.56, shadow=True), "0 0 1024 1024", 1024, 1024, "Switchloft app icon")
# 5. social preview 1280x640 (GitHub)
ls = 640/ total_w * 0.62 * 1280/640
lw = total_w*ls*0.0 
sc = 760/total_w
lx = (1280-760)/2; ly = 250 - top*sc - (bot-top)*sc/2
soc = (f'<rect width="1280" height="640" fill="{NIGHT}"/>'
       f'<g transform="translate({lx:.1f} {ly:.1f}) scale({sc:.4f})">{lockup(GREEN, INK_D, "ms")}</g>'
       f'<text x="640" y="430" text-anchor="middle" font-family="Inter, Helvetica, Arial, sans-serif" font-size="40" fill="#AEBAC1">All your sessions under one roof.</text>'
       f'<text x="640" y="490" text-anchor="middle" font-family="Inter, Helvetica, Arial, sans-serif" font-size="26" fill="#8696A0">Open-source desktop client for WAHA · Windows · macOS · Linux</text>')
write("social/switchloft-social.svg", soc, "0 0 1280 640", 1280, 640, "Switchloft social preview")
print("lockup", round(total_w), round(bot-top), "k", round(k,2))
