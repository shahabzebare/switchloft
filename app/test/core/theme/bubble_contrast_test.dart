// Spec M3-11, AC6 (R12): every text color on a message bubble reaches WCAG
// AA, 4.5:1, against the bubble it sits on, in light and dark; a quote's
// text also against the quote's tinted background. Icons (the ticks)
// reach WCAG's 3:1 for graphics.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/tokens.dart';

/// WCAG 2.1's contrast ratio of two opaque colors.
double contrast(Color a, Color b) {
  final la = a.computeLuminance();
  final lb = b.computeLuminance();
  final (hi, lo) = la > lb ? (la, lb) : (lb, la);
  return (hi + 0.05) / (lo + 0.05);
}

const _text = 4.5;
const _graphics = 3.0;

void main() {
  test('the contrast of black on white is 21 and of a color on itself 1', () {
    expect(
      contrast(const Color(0xFF000000), const Color(0xFFFFFFFF)),
      closeTo(21, 0.001),
    );
    expect(
      contrast(const Color(0xFF3B4A54), const Color(0xFF3B4A54)),
      closeTo(1, 0.001),
    );
  });

  for (final brightness in Brightness.values) {
    final palette = SwitchloftColors.of(brightness);
    for (final outgoing in [false, true]) {
      final ink = SwitchloftBubbleColors.of(brightness, outgoing: outgoing);
      final name = '${brightness.name}, ${outgoing ? 'sent' : 'received'}';

      test('$name: the bubble is the palette\'s bubble', () {
        expect(ink.bubble, outgoing ? palette.bubbleOut : palette.bubbleIn);
      });

      final onBubble = {
        'body': ink.body,
        'time, Edited and deleted (meta)': ink.meta,
        'link': ink.link,
        'mention': ink.mention,
      };
      for (final MapEntry(key: what, value: color) in onBubble.entries) {
        test('$name: $what reaches 4.5:1 on the bubble', () {
          expect(contrast(color, ink.bubble), greaterThanOrEqualTo(_text));
        });
      }

      final onQuote = {
        'quote text (meta)': ink.meta,
        'quote sender (mention)': ink.mention,
      };
      for (final MapEntry(key: what, value: color) in onQuote.entries) {
        test('$name: $what reaches 4.5:1 on the quote', () {
          expect(contrast(color, ink.quote), greaterThanOrEqualTo(_text));
        });
      }

      final icons = {
        'grey ticks (meta)': ink.meta,
        'read ticks': ink.tickRead,
        'failed mark': ink.tickError,
      };
      for (final MapEntry(key: what, value: color) in icons.entries) {
        test('$name: $what reach 3:1 on the bubble', () {
          expect(contrast(color, ink.bubble), greaterThanOrEqualTo(_graphics));
        });
      }
    }

    test('${brightness.name}: every sender name reaches 4.5:1 on a '
        'received bubble (R9)', () {
      final bubble = palette.bubbleIn;
      final names = SwitchloftBubbleColors.senders(brightness);
      expect(names.length, greaterThanOrEqualTo(8));
      for (final color in names) {
        expect(
          contrast(color, bubble),
          greaterThanOrEqualTo(_text),
          reason: '$color',
        );
      }
    });
  }
}
