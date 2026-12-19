// Every token in both palettes, against the table in spec M1-17 (AC2).
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/tokens.dart';

/// The spec's table, as written there: `name #light/#dark`.
const _table = '''
bg #F0F2F5/#0B141A   surface #FFFFFF/#111B21   surface2 #E9EDEF/#1A252C   surface3 #DDE3E6/#233139
line #D1D7DB/#222E35  line2 #BCC5CA/#34434C    ink #111B21/#E9EDEF   ink2 #3B4A54/#AEBAC1   ink3 #5A6A74/#8D9DA7
accent #008069/#00A884  accent2 #006B58/#06CF9C  accentSoft #EDF8F4/#0B2B26  onAccent #FFFFFF/#0B141A
ok #11784A/#4BCB8E  okSoft #DCF2E5/#11301F   warn #8F5D00/#EBB24E  warnSoft #FAEDCF/#33270E
crit #BE2F2F/#F27474  critSoft #FAE1E1/#3A1818  idle #626A7F/#959DB2  idleSoft #E5E7EE/#222732
info #0B6EB0/#53BDEB  infoSoft #E1EFF9/#0E2A38
chatBg #EFEAE2/#0B141A  bubbleIn #FFFFFF/#202C33  bubbleOut #D9FDD3/#005C4B  tick #1A8FD0/#53BDEB
''';

const _sessionsLight = '#3F5BE8 #C23A7B #BE6516 #0E7AA6 #7646CB #4A8228';
const _sessionsDark = '#8399FF #EE7AB1 #F0A257 #4CB8E6 #B28DF4 #8CC665';

/// Each token by its name in the table.
final _tokens = <String, Color Function(SwitchloftColors)>{
  'bg': (c) => c.bg,
  'surface': (c) => c.surface,
  'surface2': (c) => c.surface2,
  'surface3': (c) => c.surface3,
  'line': (c) => c.line,
  'line2': (c) => c.line2,
  'ink': (c) => c.ink,
  'ink2': (c) => c.ink2,
  'ink3': (c) => c.ink3,
  'accent': (c) => c.accent,
  'accent2': (c) => c.accent2,
  'accentSoft': (c) => c.accentSoft,
  'onAccent': (c) => c.onAccent,
  'ok': (c) => c.ok,
  'okSoft': (c) => c.okSoft,
  'warn': (c) => c.warn,
  'warnSoft': (c) => c.warnSoft,
  'crit': (c) => c.crit,
  'critSoft': (c) => c.critSoft,
  'idle': (c) => c.idle,
  'idleSoft': (c) => c.idleSoft,
  'info': (c) => c.info,
  'infoSoft': (c) => c.infoSoft,
  'chatBg': (c) => c.chatBg,
  'bubbleIn': (c) => c.bubbleIn,
  'bubbleOut': (c) => c.bubbleOut,
  'tick': (c) => c.tick,
};

/// `#RRGGBB` as an opaque color, as its hex text.
String _opaque(String hex) =>
    '0xFF${hex.substring(1).toUpperCase()}'.toLowerCase();

String _hex(Color color) =>
    '0x${color.toARGB32().toRadixString(16).padLeft(8, '0')}';

void main() {
  final rows = {
    for (final match in RegExp(
      r'(\w+) (#[0-9A-F]{6})/(#[0-9A-F]{6})',
    ).allMatches(_table))
      match.group(1)!: (light: match.group(2)!, dark: match.group(3)!),
  };

  test('the table has every token, and the palettes have each one', () {
    expect(rows.keys.toSet(), _tokens.keys.toSet());
  });

  for (final MapEntry(key: name, value: color) in _tokens.entries) {
    test('$name is as in the table, light and dark (AC2)', () {
      final row = rows[name]!;
      final light = _opaque(row.light);
      // The spec: "idleSoft ... at 50% alpha". The blueprint has it on the
      // dark one only (#22273280); the light one is opaque (#E5E7EE).
      final dark = name == 'idleSoft'
          ? _opaque(row.dark).replaceFirst('0xff', '0x80')
          : _opaque(row.dark);
      expect(_hex(color(SwitchloftColors.light)), light, reason: 'light');
      expect(_hex(color(SwitchloftColors.dark)), dark, reason: 'dark');
    });
  }

  test('the six session colors, light and dark (AC2)', () {
    expect(
      SwitchloftColors.light.sessions.map(_hex),
      _sessionsLight.split(' ').map(_opaque),
    );
    expect(
      SwitchloftColors.dark.sessions.map(_hex),
      _sessionsDark.split(' ').map(_opaque),
    );
  });

  test('of(brightness) gives the palette of that brightness', () {
    expect(SwitchloftColors.of(Brightness.light), SwitchloftColors.light);
    expect(SwitchloftColors.of(Brightness.dark), SwitchloftColors.dark);
  });

  test('lerp goes from one palette to the other (theme animations)', () {
    const light = SwitchloftColors.light;
    const dark = SwitchloftColors.dark;
    expect(light.lerp(dark, 0), light);
    expect(light.lerp(dark, 1), dark);
    final half = light.lerp(dark, 0.5);
    expect(half.bg, Color.lerp(light.bg, dark.bg, 0.5));
    expect(
      half.sessions[5],
      Color.lerp(light.sessions[5], dark.sessions[5], 0.5),
    );
    expect(light.lerp(null, 0.5), light);
  });

  test('copyWith changes only what it is given', () {
    final changed = SwitchloftColors.light.copyWith(
      accent: const Color(0xFF000000),
      sessions: const [Color(0xFF000001)],
    );
    expect(changed.accent, const Color(0xFF000000));
    expect(changed.sessions, const [Color(0xFF000001)]);
    expect(changed.bg, SwitchloftColors.light.bg);
    expect(changed, isNot(SwitchloftColors.light));
    expect(
      SwitchloftColors.light.copyWith(),
      SwitchloftColors.light,
      reason: 'equal palettes are ==',
    );
  });
}
