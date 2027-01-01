// The session status chips' labels meet WCAG AA contrast (CLAUDE.md, Theme:
// "Text must meet WCAG AA contrast"), for every tone, light and dark. A
// label is 12 px w600, normal text: it needs 4.5:1 on the chip.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/features/servers/ui/sessions_pane.dart';
import 'package:switchloft/features/servers/ui/tone.dart';

/// WCAG 2's minimum for normal text, level AA.
const _aa = 4.5;

/// WCAG 2's contrast ratio of two opaque colors.
double _contrast(Color a, Color b) {
  final la = a.computeLuminance();
  final lb = b.computeLuminance();
  final (hi, lo) = la > lb ? (la, lb) : (lb, la);
  return (hi + 0.05) / (lo + 0.05);
}

/// One status of each kind of chip: every tone, the spinning one and the
/// unknown one.
const _statuses = <SessionStatusDto>[
  SessionStatusDto.working(),
  SessionStatusDto.starting(),
  SessionStatusDto.scanQrCode(),
  SessionStatusDto.failed(),
  SessionStatusDto.stopped(),
  SessionStatusDto.unknown(status: 'NEW_STATUS'),
];

void main() {
  test('the statuses cover every tone', () {
    expect(
      _statuses.map((status) => sessionChipStyle(status).tone).toSet(),
      Tone.values.toSet(),
    );
  });

  for (final brightness in Brightness.values) {
    final colors = SwitchloftColors.of(brightness);
    // What a chip can sit on. The dark idle chip is half transparent.
    final grounds = {
      'bg': colors.bg,
      'surface': colors.surface,
      'surface2': colors.surface2,
    };

    for (final status in _statuses) {
      testWidgets('the $status chip label meets AA on every '
          'surface, ${brightness.name}', (tester) async {
        await tester.pumpWidget(
          MaterialApp(
            theme: switchloftTheme(brightness),
            localizationsDelegates: appLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: Material(
              child: Center(child: SessionStatusChip(status: status)),
            ),
          ),
        );
        final chip = find.byType(SessionStatusChip);
        final label = tester.widget<Text>(
          find.descendant(of: chip, matching: find.byType(Text)),
        );
        final ink = label.style!.color!;
        expect(ink.a, 1, reason: 'the label is opaque');
        final box = tester.widget<Container>(
          find.descendant(of: chip, matching: find.byType(Container)).first,
        );
        final fill = (box.decoration! as BoxDecoration).color!;
        for (final MapEntry(key: name, value: ground) in grounds.entries) {
          final ratio = _contrast(ink, Color.alphaBlend(fill, ground));
          expect(
            ratio,
            greaterThanOrEqualTo(_aa),
            reason:
                '${sessionChipStyle(status).tone.name} on $name: '
                '${ratio.toStringAsFixed(2)}:1',
          );
        }
      });
    }
  }
}
