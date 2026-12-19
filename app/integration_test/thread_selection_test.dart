// Selection across bubbles (mode A) in the thread spike against the real
// 10k chat, on macOS (spec P0-12, R3). Run with `just spike-selection`: a
// profile build driven by `flutter drive`.
//
// Each R3 scenario is driven with real gestures and keys, recorded from
// inside the app, and gives a result row instead of failing the run. The
// clipboard is intercepted at Flutter's platform channel, so the run reads
// the text Flutter hands to the system without touching the clipboard.
//
// test_driver/spike_driver.dart writes the rows and the frame timings into
// docs/spikes/P0-12-selection.md, the GIFs into app/build/spike-recordings/
// and the stills into app/build/spike-screenshots/.
import 'dart:async';
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/text/text_direction.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
import 'package:switchloft/spikes/thread/frame_report.dart';
import 'package:switchloft/spikes/thread/selection/thread_selection.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';
import 'package:switchloft/spikes/thread/thread_source.dart';
import 'package:switchloft/src/rust/api/spike.dart';
import 'package:window_manager/window_manager.dart';

import 'spike_support.dart';

const _shot = ValueKey('shot');

/// Recordings are captured at this share of the window's pixels.
const double _recordScale = 0.75;

/// One row of the results table.
typedef _Row = ({String scenario, String result, String notes, String gif});

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('selection across bubbles on macOS (P0-12 R3)', (tester) async {
    await startApp(tester); // Rust core and the 1280×800 window
    final dir = findFixtureDir();
    expect(dir, isNotNull, reason: 'run `just fixtures` first');

    final copied = <String>[];
    binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied.add((call.arguments as Map)['text'] as String);
        }
        if (call.method == 'Clipboard.hasStrings') return {'value': false};
        return null;
      },
    );

    // Framework errors are collected for R4 and printed, not thrown. The
    // test framework's own reports (a failed expect, an exception in the
    // test) still fail the test.
    final errors = <String>[];
    final previousOnError = FlutterError.onError;
    FlutterError.onError = (details) {
      final first = details.exceptionAsString().split('\n').first;
      debugPrint('P0-12 error (${details.library}): $first');
      if (details.library == 'Flutter test framework') {
        previousOnError?.call(details);
      } else {
        errors.add(first);
      }
    };

    final direction = ValueNotifier(TextDirection.ltr);
    try {
      await tester.pumpWidget(
        MaterialApp(
          debugShowCheckedModeBanner: false,
          theme: switchloftTheme(Brightness.light),
          builder: (context, child) => ValueListenableBuilder(
            valueListenable: direction,
            builder: (context, value, _) => Directionality(
              textDirection: value,
              child: RepaintBoundary(key: _shot, child: child),
            ),
          ),
          home: ThreadSpikeScreen(
            source: BridgeThreadSource(dir!),
            selectionMode: SelectionMode.area,
          ),
        ),
      );
      await pumpUntil(
        tester,
        () => find.byType(ThreadSpikeScreen).evaluate().isNotEmpty,
      );
      final state = tester.state<ThreadSpikeScreenState>(
        find.byType(ThreadSpikeScreen),
      );
      await pumpUntil(tester, () => state.controller.length > 0);
      final window = WindowManager.instance.getCurrent();
      window
        ?..isAlwaysOnTop = true
        ..show()
        ..focus();
      binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
      await pumpFor(tester, const Duration(milliseconds: 1500));

      final run = _Run(tester, state, copied);
      final rows = <_Row>[];
      final recordings = <String, List<Map<String, Object>>>{};
      final stills = <String, String>{};

      Future<void> record(String name, Future<void> Function() action) async {
        recordings[name] = await run.record(action);
      }

      // 1, 3, 5: a drag across bubbles, copied with Cmd+C, oldest first.
      late String expected;
      late List<int> dragged;
      await record('p0-12-drag', () async {
        final shown = run.onScreen();
        final picked = shown.sublist(shown.length - 4);
        dragged = [for (final m in picked) m.pk];
        expected = run.joined(dragged);
        await run.dragAcross(picked.first.pk, picked.last.pk);
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
      });
      final dragCopy = copied.lastOrNull;
      final inOrder =
          dragCopy != null &&
          dragCopy.split('\n').length == dragged.length &&
          _diffLines(expected, dragCopy).length <= dragged.length;
      rows.add((
        scenario: 'Drag across ${dragged.length} bubbles, then Cmd+C',
        result: _result(expected, dragCopy),
        notes: _notes(expected, dragCopy, '${dragged.length} texts'),
        gif: 'p0-12-drag',
      ));
      rows.add((
        scenario: 'Order of the copied text in the reversed list',
        result: inOrder ? 'Pass' : 'Fail',
        notes:
            'One line per bubble, oldest first (pks '
            '${dragged.join(', ')}, top to bottom), one line break between '
            'bubbles. The line contents are the row above.',
        gif: 'p0-12-drag',
      ));

      // 3: the context menu's Copy, on the same selection.
      final beforeMenu = copied.length;
      await record('p0-12-context-menu', () async {
        await run.rightClick(dragged[1]);
        await pumpUntil(tester, () => find.text('Copy').evaluate().isNotEmpty);
        await pumpFor(tester, const Duration(milliseconds: 500));
        await tester.tap(find.text('Copy'));
        await pumpFor(tester, const Duration(milliseconds: 300));
      });
      final menuCopy = copied.length > beforeMenu ? copied.last : null;
      rows.add((
        scenario: 'Right-click, Copy',
        result: _result(expected, menuCopy),
        notes:
            'The menu shows Copy and Select All. '
            '${menuCopy == dragCopy ? 'Copy copied the same text as Cmd+C. ' : ''}'
            '${_notes(expected, menuCopy, 'texts')}',
        gif: 'p0-12-context-menu',
      ));

      // 4: scroll the selection out of view and back, copying each time.
      String? outCopy;
      String? backCopy;
      await record('p0-12-scroll-out', () async {
        await run.dragAcross(dragged.first, dragged.last);
        final height = state.scrollController.position.viewportDimension;
        await run.scrollBy(3 * height);
        await pumpFor(tester, const Duration(milliseconds: 600));
        var before = copied.length;
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
        outCopy = copied.length > before ? copied.last : null;
        await run.scrollBy(-3 * height);
        await pumpFor(tester, const Duration(milliseconds: 600));
        before = copied.length;
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
        backCopy = copied.length > before ? copied.last : null;
      });
      final highlighted = run.isHighlighted(dragged.first);
      final kept =
          outCopy != null && outCopy == dragCopy && backCopy == dragCopy;
      rows.add((
        scenario: 'Scroll the selection out of view (disposed) and back',
        result: kept ? 'Pass' : 'Fail',
        notes:
            '${kept ? 'Out of view and back in view, Cmd+C copied the same text as before scrolling. ' : 'Out of view: ${_notes(expected, outCopy, 'texts')} Back in view: ${_notes(expected, backCopy, 'texts')} '}'
            'The highlight ${highlighted ? 'is' : 'is not'} shown again.',
        gif: 'p0-12-scroll-out',
      ));

      // 2: drag past the top edge so the list scrolls while selecting.
      late ({double scrolled, String want}) auto;
      await record('p0-12-auto-scroll', () async {
        await run.clearSelection();
        auto = await run.dragPastTop();
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
      });
      final autoCopy = copied.lastOrNull ?? '';
      final wantLines = auto.want.split('\n');
      final gotCount = _lineCount(autoCopy);
      final short = wantLines.length - gotCount;
      final autoTail = short > 0
          ? wantLines.sublist(short).join('\n')
          : auto.want;
      rows.add((
        scenario: 'Drag past the top edge: the list scrolls while selecting',
        result: auto.scrolled > 0 && autoCopy == auto.want ? 'Pass' : 'Fail',
        notes:
            'Scrolled ${auto.scrolled.round()} px while held 12 px above the '
            'list for 2 s. The copy has $gotCount of the '
            '${wantLines.length} texts from the top of the view down to '
            'where the drag started'
            '${short > 0 ? ': it stops $short bubbles below the top of the view' : ''}. '
            '${_notes(autoTail, autoCopy, '$gotCount texts')}',
        gif: 'p0-12-auto-scroll',
      ));

      // 6: Arabic, English and mixed bubbles, in both app directions.
      final bidi = await run.findBidiRun();
      for (final rtl in [false, true]) {
        final name = 'p0-12-bidi-${rtl ? 'rtl' : 'ltr'}';
        String? got;
        late String want;
        await record(name, () async {
          direction.value = rtl ? TextDirection.rtl : TextDirection.ltr;
          await state.controller.jumpTo(bidi.first);
          await pumpFor(tester, const Duration(milliseconds: 2200));
          want = run.joined(bidi);
          await run.dragAcross(bidi.first, bidi.last);
          await run.pressWithMeta(LogicalKeyboardKey.keyC);
          got = copied.lastOrNull;
        });
        stills['$name-whole'] = await run.still();
        await run.dragAcross(bidi[0], bidi[1], partial: true);
        await pumpFor(tester, const Duration(milliseconds: 300));
        stills['$name-partial'] = await run.still();
        rows.add((
          scenario:
              'Arabic, English and mixed bubbles, '
              '${rtl ? 'RTL' : 'LTR'} app',
          result: _result(want, got),
          notes:
              '${_notes(want, got, '3 texts')} Stills `$name-whole.png` and '
              '`$name-partial.png` show the highlight, for an Arabic reader '
              'to check (R4).',
          gif: name,
        ));
      }
      direction.value = TextDirection.ltr;
      await state.scrollToLatest();
      await pumpFor(tester, const Duration(milliseconds: 1500));

      // 7: frame times while scrolling, without and with a large selection.
      await run.clearSelection();
      final plain = await run.timedScroll();
      await run.pressWithMeta(LogicalKeyboardKey.keyA);
      await pumpFor(tester, const Duration(milliseconds: 300));
      await run.pressWithMeta(LogicalKeyboardKey.keyC);
      final all = copied.lastOrNull ?? '';
      await run.clearSelection();
      await run.dragPastTop(hold: const Duration(seconds: 8));
      await run.pressWithMeta(LogicalKeyboardKey.keyC);
      final big = copied.lastOrNull ?? '';
      final selected = await run.timedScroll();
      await record('p0-12-large-selection', () async {
        final height = state.scrollController.position.viewportDimension;
        await run.scrollBy(4 * height);
        await run.scrollBy(-4 * height);
      });
      final refreshRate = tester.view.display.refreshRate;
      rows.add((
        scenario: 'Frame times while a large selection exists',
        result: 'See the timings',
        notes:
            'Cmd+A selects only the bubbles built at that moment: '
            '${_lineCount(all)} texts. So the large selection is an 8 s drag '
            'past the top edge: ${_lineCount(big)} texts (${big.length} '
            'characters), then scrolling up 20 viewports and down again.',
        gif: 'p0-12-large-selection',
      ));

      // Mode B, for the decision (R5): the same mixed message, per bubble.
      await tester.tap(find.byKey(const ValueKey('selection-mode')));
      await pumpFor(tester, const Duration(milliseconds: 800));
      expect(state.selectionMode, SelectionMode.perBubble);
      final mixed = bidi.firstWhere(run.isMixed);
      String? bDrag;
      String? bMenu;
      String? bKey;
      late String mixedText;
      late String mixedBody;
      await record('p0-12-mode-b', () async {
        await state.controller.jumpTo(mixed);
        await pumpFor(tester, const Duration(milliseconds: 2200));
        mixedText = run.plainText(mixed);
        mixedBody = run.body(mixed);
        await run.dragAcross(mixed, mixed, overshoot: true);
        var before = copied.length;
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
        bDrag = copied.length > before ? copied.last : null;
        before = copied.length;
        await run.rightClick(mixed);
        await pumpUntil(tester, () => find.text('Copy').evaluate().isNotEmpty);
        await pumpFor(tester, const Duration(milliseconds: 400));
        await tester.tap(find.text('Copy'));
        await pumpFor(tester, const Duration(milliseconds: 300));
        bMenu = copied.length > before ? copied.last : null;
        await tester.tapAt(
          tester.getCenter(find.byKey(ValueKey('body-$mixed'))),
          kind: PointerDeviceKind.mouse,
        );
        await pumpFor(tester, const Duration(milliseconds: 300));
        before = copied.length;
        await run.pressWithMeta(LogicalKeyboardKey.keyC);
        bKey = copied.length > before ? copied.last : null;
      });
      rows.addAll([
        (
          scenario:
              'Mode B: drag over the mixed message and past its end, then '
              'Cmd+C',
          result: _result(mixedText, bDrag),
          notes: _notes(mixedText, bDrag, 'whole text'),
          gif: 'p0-12-mode-b',
        ),
        (
          scenario: 'Mode B: right-click the mixed message, Copy',
          result: _result(mixedBody, bMenu),
          notes: _notes(mixedBody, bMenu, 'whole message'),
          gif: 'p0-12-mode-b',
        ),
        (
          scenario: 'Mode B: click the mixed message, Cmd+C',
          result: _result(mixedBody, bKey),
          notes: _notes(mixedBody, bKey, 'whole message'),
          gif: 'p0-12-mode-b',
        ),
      ]);

      binding.reportData = {
        'selection_report': _markdown(
          rows,
          errors,
          plain,
          selected,
          refreshRate,
        ),
        'window':
            '${tester.view.physicalSize.width ~/ tester.view.devicePixelRatio}'
            '×${tester.view.physicalSize.height ~/ tester.view.devicePixelRatio}'
            ' logical px at ${tester.view.devicePixelRatio}×',
        'refresh_rate': refreshRate,
        'recordings': recordings,
        'screenshots': stills,
      };
      window?.isAlwaysOnTop = false;
    } finally {
      FlutterError.onError = previousOnError;
      binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      );
    }
  }, timeout: const Timeout(Duration(minutes: 20)));
}

String _markdown(
  List<_Row> rows,
  List<String> errors,
  FrameReport plain,
  FrameReport selected,
  double refreshRate,
) => [
  '| Scenario (R3) | Result | Notes | Recording |',
  '|---|---|---|---|',
  for (final row in rows)
    '| ${row.scenario} | ${row.result} | ${row.notes} | [${row.gif}](#${row.gif}) |',
  '',
  errors.isEmpty
      ? '**Errors logged during the run:** none.'
      : '**Errors logged during the run:** ${errors.length}: '
            '${errors.toSet().map((e) => '`$e`').join(', ')}.',
  '',
  '**Frame times, scrolling up 20 viewports and down again, no selection:**',
  '',
  plain.toMarkdown(refreshRate: refreshRate),
  '',
  '**The same, with a large selection (an 8 s drag past the top edge):**',
  '',
  selected.toMarkdown(refreshRate: refreshRate),
].join('\n');

String _result(String want, String? got) => got == want ? 'Pass' : 'Fail';

/// "Copied the [what]" when [got] is [want], or what differs, line by line.
String _notes(String want, String? got, String what) {
  if (got == want) return 'Copied the $what.';
  if (got == null) return 'Nothing was copied.';
  final lines = _diffLines(want, got);
  return lines.isEmpty
      ? 'Copied ${jsonEncode(got)}, expected ${jsonEncode(want)}.'
      : '${lines.join('; ')}.';
}

/// Each line of [got] that differs from the same line of [want]: what it
/// lacks or adds. Empty when the line counts differ.
List<String> _diffLines(String want, String got) {
  final a = want.split('\n');
  final b = got.split('\n');
  if (a.length != b.length) return const [];
  return [
    for (var i = 0; i < a.length; i++)
      if (a[i] != b[i]) 'line ${i + 1} ${_diffLine(a[i], b[i])}',
  ];
}

String _diffLine(String want, String got) {
  var p = 0;
  while (p < want.length && p < got.length && want[p] == got[p]) {
    p++;
  }
  var s = 0;
  while (s < want.length - p &&
      s < got.length - p &&
      want[want.length - 1 - s] == got[got.length - 1 - s]) {
    s++;
  }
  final missing = want.substring(p, want.length - s);
  final extra = got.substring(p, got.length - s);
  return '${[if (missing.isNotEmpty) 'lacks ${jsonEncode(missing)}', if (extra.isNotEmpty) 'adds ${jsonEncode(extra)}'].join(' and ')} '
      '(of ${jsonEncode(want)})';
}

int _lineCount(String text) =>
    text.isEmpty ? 0 : '\n'.allMatches(text).length + 1;

/// The moves of the run, on the thread spike's screen.
class _Run {
  _Run(this.tester, this.state, this.copied);

  final WidgetTester tester;
  final ThreadSpikeScreenState state;
  final List<String> copied;

  Rect get _view => tester.getRect(find.byType(CustomScrollView));

  Finder _body(int pk) => find.byKey(ValueKey('body-$pk'));

  /// Messages with text whose body is fully on screen, top to bottom.
  List<SpikeMessageDto> onScreen() {
    final view = _view;
    final shown = <(double, SpikeMessageDto)>[];
    for (final m in [...state.controller.newer, ...state.controller.older]) {
      if (m.body.isEmpty || _body(m.pk).evaluate().isEmpty) continue;
      final rect = tester.getRect(_body(m.pk));
      if (rect.top >= view.top + 4 && rect.bottom <= view.bottom - 4) {
        shown.add((rect.top, m));
      }
    }
    shown.sort((a, b) => a.$1.compareTo(b.$1));
    return [for (final (_, m) in shown) m];
  }

  /// The text a selection of [pk]'s whole body copies.
  String plainText(int pk) => tester
      .widget<RichText>(
        find.descendant(of: _body(pk), matching: find.byType(RichText)).first,
      )
      .text
      .toPlainText(includeSemanticsLabels: false);

  /// The texts of the messages with text from [pks.first] to [pks.last],
  /// oldest first, one line each.
  String joined(List<int> pks) {
    final from = pks.reduce((a, b) => a < b ? a : b);
    final to = pks.reduce((a, b) => a > b ? a : b);
    final loaded = [...state.controller.older, ...state.controller.newer]
      ..sort((a, b) => a.pk.compareTo(b.pk));
    return [
      for (final m in loaded)
        if (m.pk >= from && m.pk <= to && m.body.isNotEmpty) plainText(m.pk),
    ].join('\n');
  }

  /// The texts built during the upward drag, by pk.
  final Map<int, String> _texts = {};

  /// Where a drag starts or ends on [pk]'s body: its first character
  /// (top, start side) or its last (bottom, end side). With [partial], the
  /// middle of the body.
  Offset _edge(int pk, {required bool start, bool partial = false}) {
    final rect = tester.getRect(_body(pk));
    if (partial) return rect.center;
    final rtl = firstStrongDirection(plainText(pk)) == StrongDirection.rtl;
    final left = start != rtl; // LTR text starts on the left
    return Offset(
      left ? rect.left + 1 : rect.right - 1,
      start ? rect.top + 2 : rect.bottom - 2,
    );
  }

  /// Drags the mouse from the start of [fromPk]'s text to the end of
  /// [toPk]'s, in steps a user's hand would take. With [overshoot], the
  /// drag ends 20 px below [toPk]'s bubble.
  Future<void> dragAcross(
    int fromPk,
    int toPk, {
    bool partial = false,
    bool overshoot = false,
  }) async {
    final from = _edge(fromPk, start: true, partial: partial);
    var to = _edge(toPk, start: false, partial: partial);
    if (overshoot) {
      final bubble = tester.getRect(
        find
            .ancestor(of: _body(toPk), matching: find.byType(DecoratedBox))
            .first,
      );
      to = Offset(to.dx, bubble.bottom + 20);
    }
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    for (var i = 1; i <= 12; i++) {
      await gesture.moveTo(Offset.lerp(from, to, i / 12)!);
      await pumpFor(tester, const Duration(milliseconds: 40));
    }
    await gesture.up();
    await pumpFor(tester, const Duration(milliseconds: 300));
  }

  /// Starts on the bottom text on screen and drags up past the list's top
  /// edge, holding there for [hold]. Returns how far the list scrolled and
  /// the texts from the top of the view down to the start, one line each.
  Future<({double scrolled, String want})> dragPastTop({
    Duration hold = const Duration(seconds: 2),
  }) async {
    final shown = onScreen();
    final start = shown.last;
    for (final m in [...state.controller.older, ...state.controller.newer]) {
      if (m.body.isNotEmpty && _body(m.pk).evaluate().isNotEmpty) {
        _texts[m.pk] = plainText(m.pk);
      }
    }
    final before = state.scrollController.position.pixels;
    final from = _edge(start.pk, start: false);
    final above = Offset(from.dx, _view.top - 12);
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    for (var i = 1; i <= 10; i++) {
      await gesture.moveTo(Offset.lerp(from, above, i / 10)!);
      await pumpFor(tester, const Duration(milliseconds: 40));
    }
    await pumpFor(tester, hold);
    final scrolled = state.scrollController.position.pixels - before;
    // Remember the texts built while scrolling, before letting go.
    for (final m in [...state.controller.older, ...state.controller.newer]) {
      if (m.body.isNotEmpty && _body(m.pk).evaluate().isNotEmpty) {
        _texts[m.pk] = plainText(m.pk);
      }
    }
    await gesture.up();
    await pumpFor(tester, const Duration(milliseconds: 300));
    // The texts from the top of the view down to the start, at the end.
    final top = onScreen().first.pk;
    final pks = _texts.keys.where((pk) => pk >= top && pk <= start.pk).toList()
      ..sort();
    return (
      scrolled: scrolled,
      want: [for (final pk in pks) _texts[pk]!].join('\n'),
    );
  }

  /// The message text of [pk], as sent, with its WhatsApp markers.
  String body(int pk) => [
    ...state.controller.older,
    ...state.controller.newer,
  ].firstWhere((m) => m.pk == pk).body;

  /// True when [pk]'s text has both Arabic and Latin letters.
  bool isMixed(int pk) {
    final text = body(pk);
    return RegExp('[\u0600-\u06FF]').hasMatch(text) &&
        RegExp('[A-Za-z]').hasMatch(text);
  }

  /// Right-clicks the middle of [pk]'s text.
  Future<void> rightClick(int pk) async {
    await tester.tapAt(
      tester.getCenter(_body(pk)),
      buttons: kSecondaryMouseButton,
      kind: PointerDeviceKind.mouse,
    );
    await pumpFor(tester, const Duration(milliseconds: 200));
  }

  /// Clicks the empty space at the start of the thread, which clears the
  /// selection.
  Future<void> clearSelection() async {
    final view = _view;
    await tester.tapAt(
      Offset(view.left + 4, view.center.dy),
      kind: PointerDeviceKind.mouse,
    );
    await pumpFor(tester, const Duration(milliseconds: 300));
  }

  /// Presses Cmd and [key] (C or A). The physical keys are given because
  /// the simulator finds them by debug name, which profile builds drop.
  Future<void> pressWithMeta(LogicalKeyboardKey key) async {
    const meta = LogicalKeyboardKey.metaLeft;
    const physicalMeta = PhysicalKeyboardKey.metaLeft;
    final physical = key == LogicalKeyboardKey.keyA
        ? PhysicalKeyboardKey.keyA
        : PhysicalKeyboardKey.keyC;
    await tester.sendKeyDownEvent(meta, physicalKey: physicalMeta);
    await tester.sendKeyEvent(key, physicalKey: physical);
    await tester.sendKeyUpEvent(meta, physicalKey: physicalMeta);
    await pumpFor(tester, const Duration(milliseconds: 200));
  }

  /// True when [pk]'s text is on screen with a selection highlight: its
  /// paragraph has a selection.
  bool isHighlighted(int pk) {
    final found = find.descendant(
      of: _body(pk),
      matching: find.byType(RichText),
    );
    if (found.evaluate().isEmpty) return false;
    final paragraph = tester.renderObject<RenderParagraph>(found.first);
    return paragraph.selections.isNotEmpty;
  }

  /// Three messages in a row with text: one Arabic, one English and one
  /// mixed, in any order. Jumps around the chat until it finds them.
  Future<List<int>> findBidiRun() async {
    final arabic = RegExp('[؀-ۿ]');
    final latin = RegExp('[A-Za-z]');
    String kind(String t) => arabic.hasMatch(t)
        ? (latin.hasMatch(t) ? 'mixed' : 'arabic')
        : 'english';
    for (var attempt = 0; attempt < 40; attempt++) {
      final loaded =
          [
              ...state.controller.older,
              ...state.controller.newer,
            ].where((m) => m.body.isNotEmpty && m.reply == null).toList()
            ..sort((a, b) => a.pk.compareTo(b.pk));
      for (var i = 0; i + 2 < loaded.length; i++) {
        final run = loaded.sublist(i, i + 3);
        if (run.last.pk - run.first.pk != 2) continue;
        if (run.any((m) => m.body.length > 120)) continue;
        if ({for (final m in run) kind(m.body)}.length == 3) {
          return [for (final m in run) m.pk];
        }
      }
      await state.jumpToRandom();
      await pumpFor(tester, const Duration(milliseconds: 400));
    }
    throw StateError('no Arabic, English and mixed run found');
  }

  /// Scrolls [distance] pixels (positive is up, toward older messages), 80
  /// px a frame, waiting at an end for the next page.
  Future<void> scrollBy(double distance) {
    final finished = Completer<void>();
    final step = distance.sign * 80;
    var left = distance.abs();
    void onFrame(Duration _) {
      final position = state.scrollController.position;
      if (!state.mounted || left <= 0) {
        finished.complete();
        return;
      }
      final target = (position.pixels + step).clamp(
        position.minScrollExtent,
        position.maxScrollExtent,
      );
      final atEnd = step > 0
          ? state.controller.reachedOldest
          : state.controller.reachedNewest;
      if (target == position.pixels && atEnd) {
        finished.complete();
        return;
      }
      left -= (target - position.pixels).abs();
      state.scrollController.jumpTo(target);
      SchedulerBinding.instance.scheduleFrameCallback(onFrame);
    }

    SchedulerBinding.instance.scheduleFrameCallback(onFrame);
    return finished.future;
  }

  /// Frame timings of scrolling up 20 viewports and down again.
  Future<FrameReport> timedScroll() async {
    final height = state.scrollController.position.viewportDimension;
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> batch) => timings.addAll(batch);
    await pumpFor(tester, const Duration(milliseconds: 1500));
    SchedulerBinding.instance.addTimingsCallback(collect);
    try {
      await scrollBy(20 * height);
      await scrollBy(-20 * height);
      await Future<void>.delayed(const Duration(milliseconds: 1500));
    } finally {
      SchedulerBinding.instance.removeTimingsCallback(collect);
    }
    return FrameReport.fromTimings(timings);
  }

  /// The app's frames while [action] runs, from a settled screen.
  Future<List<Map<String, Object>>> record(
    Future<void> Function() action,
  ) async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(_shot),
    );
    final frames = <Map<String, Object>>[];
    final watch = Stopwatch()..start();
    int? doneAt;
    unawaited(
      Future<void>.delayed(
        const Duration(milliseconds: 400),
        action,
      ).whenComplete(() => doneAt = watch.elapsedMilliseconds),
    );
    while (doneAt == null || watch.elapsedMilliseconds < doneAt! + 800) {
      final image = await boundary.toImage(pixelRatio: _recordScale);
      final at = watch.elapsedMilliseconds;
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      image.dispose();
      frames.add({'ms': at, 'png': base64Encode(png!.buffer.asUint8List())});
    }
    return frames;
  }

  /// A still of the app at full size, as a base64 PNG.
  Future<String> still() async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(_shot),
    );
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    return base64Encode(png!.buffer.asUint8List());
  }
}
