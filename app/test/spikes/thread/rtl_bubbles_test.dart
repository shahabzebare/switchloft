import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';

import 'fake_thread_source.dart';

// P0-13 (#14): bubble sides, time and ticks in both app directions, checked
// with rectangles rather than images (AC2).

void main() {
  for (final direction in TextDirection.values) {
    final rtl = direction == TextDirection.rtl;
    testWidgets('sent bubbles sit on the end side and received ones on the '
        'start side, with the time and ticks at the end, in ${direction.name} '
        '(R2, AC2)', (tester) async {
      tester.view.physicalSize = const Size(800, 600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          home: Directionality(
            textDirection: direction,
            child: Scaffold(
              body: Column(
                children: [
                  MessageBubble(
                    message: textMessage(1, body: 'صباح الخير', fromMe: false),
                    maxWidth: 400,
                  ),
                  MessageBubble(
                    message: textMessage(2, body: 'Good morning', fromMe: true),
                    maxWidth: 400,
                  ),
                ],
              ),
            ),
          ),
        ),
      );
      Rect box(int pk) => tester.getRect(
        find
            .ancestor(
              of: find.byKey(ValueKey('body-$pk')),
              matching: find.byType(DecoratedBox),
            )
            .first,
      );
      final received = box(1);
      final sent = box(2);
      // The row has 12 px of padding on each side.
      if (rtl) {
        expect(received.right, moreOrLessEquals(788));
        expect(sent.left, moreOrLessEquals(12));
      } else {
        expect(received.left, moreOrLessEquals(12));
        expect(sent.right, moreOrLessEquals(788));
      }

      // The time sits at the bubble's end, inside its 8 px padding; a sent
      // bubble's ticks sit after the time, on the end side.
      for (final (pk, bubble) in [(1, received), (2, sent)]) {
        final time = tester.getRect(find.byKey(ValueKey('time-$pk')));
        expect(bubble.contains(time.center), isTrue);
        if (pk == 1) {
          expect(
            rtl ? time.left : time.right,
            moreOrLessEquals(rtl ? bubble.left + 8 : bubble.right - 8),
          );
        }
      }
      expect(find.byKey(const ValueKey('ticks-1')), findsNothing);
      final ticks = tester.getRect(find.byKey(const ValueKey('ticks-2')));
      final time = tester.getRect(find.byKey(const ValueKey('time-2')));
      expect(
        rtl ? ticks.left : ticks.right,
        moreOrLessEquals(rtl ? sent.left + 8 : sent.right - 8),
      );
      expect(rtl ? ticks.right <= time.left : ticks.left >= time.right, isTrue);
    });
  }
}
