// The add-server dialog (spec M1-20): its fields and keys (R3), the probe's
// steps (R4, AC1), what each error says (R5, AC2), the http warning (R6),
// and the key that is cleared after every submit (R7, AC4).
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/features/servers/state/probe_rows.dart';
import 'package:switchloft/features/servers/ui/add_server_dialog.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

const _urlKey = ValueKey('add-server-url');
const _keyKey = ValueKey('add-server-key');
const _nameKey = ValueKey('add-server-name');
const _sessionKey = ValueKey('add-server-session');
const _submitKey = ValueKey('add-server-submit');

/// A core that keeps each add_server call and answers it with [answer].
class _AddingCore extends FakeCoreApi {
  _AddingCore({super.servers});

  final List<AddServerInput> calls = [];

  /// The answer to the next call: a server, or a [BridgeError] to throw.
  FutureOr<ServerDto> Function(AddServerInput input) answer = (input) =>
      fakeServer(id: 'added', name: input.name ?? 'Added', sessionCount: 0);

  @override
  Future<ServerDto> addServer(AddServerInput input) async {
    calls.add(input);
    return answer(input);
  }
}

TextField _field(WidgetTester tester, Key key) =>
    tester.widget<TextField>(find.byKey(key));

String _text(WidgetTester tester, Key key) =>
    _field(tester, key).controller!.text;

/// The app with no server, and the dialog open from the Inbox's call to
/// action.
Future<void> _open(WidgetTester tester, FakeCoreApi core) async {
  await pumpSwitchloft(tester, core: core);
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('add-first-server')));
  await tester.pumpAndSettle();
  expect(find.byType(AddServerDialog), findsOneWidget);
}

Future<void> _fill(
  WidgetTester tester, {
  String url = 'https://waha.example.com',
  String key = 'secret-key',
  String? name,
}) async {
  await tester.enterText(find.byKey(_urlKey), url);
  await tester.enterText(find.byKey(_keyKey), key);
  if (name != null) await tester.enterText(find.byKey(_nameKey), name);
}

Future<void> _submit(WidgetTester tester) async {
  await tester.tap(find.byKey(_submitKey));
  await tester.pump();
}

ProbeRowState _row(WidgetTester tester, ProbeRow row) =>
    tester.widget<ProbeStepRow>(find.byKey(ValueKey(row))).state;

List<ProbeRowState> _rows(WidgetTester tester) => [
  for (final row in ProbeRow.values) _row(tester, row),
];

void main() {
  group('the fields (R3)', () {
    testWidgets('Server URL, an obscured API key and an optional Name; focus '
        'starts in the URL', (tester) async {
      await _open(tester, _AddingCore());
      expect(find.text(_en.serversAddTitle), findsOneWidget);
      expect(find.text(_en.serversUrlLabel), findsOneWidget);
      expect(find.text(_en.serversKeyLabel), findsOneWidget);
      expect(find.text(_en.serversNameLabel), findsOneWidget);
      expect(find.byKey(_sessionKey), findsNothing);
      expect(_field(tester, _keyKey).obscureText, isTrue);
      expect(_field(tester, _urlKey).obscureText, isFalse);
      final url = tester.widget<EditableText>(
        find.descendant(
          of: find.byKey(_urlKey),
          matching: find.byType(EditableText),
        ),
      );
      expect(url.focusNode.hasFocus, isTrue);
      // No steps before the first submit.
      expect(find.byType(ProbeStepRow), findsNothing);
    });

    testWidgets('the API key can be pasted', (tester) async {
      await _open(tester, _AddingCore());
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async => call.method == 'Clipboard.getData'
            ? <String, Object?>{'text': 'pasted-key'}
            : null,
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await tester.tap(find.byKey(_keyKey));
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.control);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.control);
      await tester.pump();
      expect(_text(tester, _keyKey), 'pasted-key');
    });

    testWidgets('submit calls add_server with the inputs and a new request id '
        'each time', (tester) async {
      final core = _AddingCore()
        ..answer = (_) => throw const BridgeError(
          code: ErrorCode.unreachable,
          message: 'refused',
        );
      await _open(tester, core);
      await _fill(tester, url: ' waha.example.com/waha ', key: 'k1');
      await _submit(tester);
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(_keyKey), 'k2');
      await tester.enterText(find.byKey(_nameKey), '  Office  ');
      await _submit(tester);
      await tester.pumpAndSettle();

      expect(core.calls, hasLength(2));
      final [first, second] = core.calls;
      expect(first.baseUrl, ' waha.example.com/waha ', reason: 'as typed');
      expect(first.apiKey, 'k1');
      expect(first.name, isNull, reason: 'a blank name is the host');
      expect(first.sessionName, isNull);
      expect(second.apiKey, 'k2');
      expect(second.name, 'Office');
      expect(first.requestId, isNotEmpty);
      expect(second.requestId, isNot(first.requestId));
    });

    testWidgets('the URL and the key are required', (tester) async {
      final core = _AddingCore();
      await _open(tester, core);
      await _submit(tester);
      expect(find.text(_en.serversUrlRequired), findsOneWidget);
      expect(find.text(_en.serversKeyRequired), findsOneWidget);
      await tester.enterText(find.byKey(_urlKey), 'https://x');
      await _submit(tester);
      expect(find.text(_en.serversUrlRequired), findsNothing);
      expect(find.text(_en.serversKeyRequired), findsOneWidget);
      expect(core.calls, isEmpty);
    });

    testWidgets('Enter submits', (tester) async {
      final core = _AddingCore();
      await _open(tester, core);
      await _fill(tester);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(core.calls, hasLength(1));
    });

    testWidgets('Esc cancels and calls nothing', (tester) async {
      final core = _AddingCore();
      await _open(tester, core);
      await _fill(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsNothing);
      expect(core.calls, isEmpty);
    });

    testWidgets('Cancel closes it and calls nothing', (tester) async {
      final core = _AddingCore();
      await _open(tester, core);
      await _fill(tester);
      await tester.tap(
        find.text(const DefaultMaterialLocalizations().cancelButtonLabel),
      );
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsNothing);
      expect(core.calls, isEmpty);
    });

    testWidgets('success closes it; the new server is listed and selected', (
      tester,
    ) async {
      final core = _AddingCore(servers: [fakeServer()]);
      final container = await pumpSwitchloft(tester, core: core);
      container.read(routerProvider).go(AppDestination.servers.path);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('servers-add')));
      await tester.pumpAndSettle();
      await _fill(tester, name: 'Lab');
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsNothing);
      expect(find.byKey(const ValueKey('server-card-added')), findsOneWidget);
      expect(find.text(_en.serversSelectHint), findsNothing);
      expect(find.text(_en.serversSessionsEmpty), findsOneWidget);
    });
  });

  group('the probe steps (R4, AC1)', () {
    const p = ProbeRowState.pending;
    const r = ProbeRowState.running;
    const d = ProbeRowState.done;
    const f = ProbeRowState.failed;

    testWidgets('a scripted ProbeProgress sequence shows each step in its '
        'state', (tester) async {
      final core = _AddingCore();
      final answer = Completer<ServerDto>();
      core.answer = (_) => answer.future;
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      final id = core.calls.single.requestId;

      Future<void> step(ProbeStepDto step, ProbeStateDto state) async {
        core.push([
          UiEvent.probeProgress(requestId: id, step: step, state: state),
        ]);
        await tester.pump();
      }

      expect(_rows(tester), [p, p, p, p, p]);
      for (final row in ProbeRow.values) {
        expect(find.text(row.label(_en)), findsOneWidget);
      }
      await step(ProbeStepDto.normalize, ProbeStateDto.running);
      expect(_rows(tester), [r, p, p, p, p]);
      await step(ProbeStepDto.ping, ProbeStateDto.done);
      expect(_rows(tester), [d, p, p, p, p]);
      await step(ProbeStepDto.version, ProbeStateDto.running);
      expect(_rows(tester), [d, r, p, p, p]);
      await step(ProbeStepDto.version, ProbeStateDto.done);
      expect(_rows(tester), [d, d, p, p, p]);
      await step(ProbeStepDto.sessions, ProbeStateDto.running);
      expect(_rows(tester), [d, d, r, p, p]);
      await step(ProbeStepDto.saveKey, ProbeStateDto.running);
      expect(_rows(tester), [d, d, d, r, p]);
      await step(ProbeStepDto.connect, ProbeStateDto.running);
      expect(_rows(tester), [d, d, d, d, r]);
      await step(ProbeStepDto.connect, ProbeStateDto.done);
      expect(_rows(tester), [d, d, d, d, d]);

      answer.complete(fakeServer(id: 'added'));
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsNothing);
    });

    testWidgets('a failed step shows as failed, and the steps after it wait', (
      tester,
    ) async {
      final core = _AddingCore();
      core.answer = (input) {
        core.push([
          UiEvent.probeProgress(
            requestId: input.requestId,
            step: ProbeStepDto.version,
            state: ProbeStateDto.failed,
          ),
        ]);
        throw const BridgeError(code: ErrorCode.wrongKey, message: 'wrong');
      };
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(_rows(tester), [d, f, p, p, p]);
    });

    testWidgets('when the call fails first, its running step shows as failed', (
      tester,
    ) async {
      final core = _AddingCore();
      core.answer = (input) {
        core.push([
          UiEvent.probeProgress(
            requestId: input.requestId,
            step: ProbeStepDto.ping,
            state: ProbeStateDto.running,
          ),
        ]);
        throw const BridgeError(code: ErrorCode.unreachable, message: 'x');
      };
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(_rows(tester), [f, p, p, p, p]);
    });

    testWidgets("another call's steps change nothing", (tester) async {
      final core = _AddingCore();
      final answer = Completer<ServerDto>();
      core.answer = (_) => answer.future;
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      core.push([
        const UiEvent.probeProgress(
          requestId: 'someone-else',
          step: ProbeStepDto.connect,
          state: ProbeStateDto.done,
        ),
      ]);
      await tester.pump();
      expect(_rows(tester), [p, p, p, p, p]);
      answer.complete(fakeServer(id: 'added'));
      await tester.pumpAndSettle();
    });

    testWidgets('a new submit starts the steps again', (tester) async {
      final core = _AddingCore();
      core.answer = (input) {
        core.push([
          UiEvent.probeProgress(
            requestId: input.requestId,
            step: ProbeStepDto.sessions,
            state: ProbeStateDto.failed,
          ),
        ]);
        throw const BridgeError(code: ErrorCode.server, message: 'x');
      };
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(_rows(tester), [d, d, f, p, p]);

      final answer = Completer<ServerDto>();
      core.answer = (_) => answer.future;
      await tester.enterText(find.byKey(_keyKey), 'again');
      await _submit(tester);
      expect(_rows(tester), [p, p, p, p, p]);
      answer.complete(fakeServer(id: 'added'));
      await tester.pumpAndSettle();
    });
  });

  group('errors (R5, AC2)', () {
    final explained = {
      ErrorCode.wrongKey: _en.serversErrorWrongKey('WAHA_API_KEY', '.env'),
      ErrorCode.unreachable: _en.serversErrorUnreachable,
      ErrorCode.tls: _en.serversErrorTls,
      ErrorCode.notWaha: _en.serversErrorNotWaha,
      ErrorCode.alreadyAdded: _en.serversErrorAlreadyAdded,
      ErrorCode.scopedSessionNotFound: _en.serversErrorScopedSessionNotFound,
    };

    test('the messages say what the spec asks', () {
      expect(explained[ErrorCode.wrongKey], contains('rejected'));
      expect(explained[ErrorCode.wrongKey], contains('WAHA_API_KEY'));
      expect(explained[ErrorCode.wrongKey], contains('.env'));
      expect(explained[ErrorCode.wrongKey], contains('logs'));
      expect(explained[ErrorCode.notWaha], contains('URL'));
      expect(explained[ErrorCode.notWaha], contains('path'));
      expect(explained.values.toSet(), hasLength(explained.length));
    });

    for (final MapEntry(key: code, value: message) in explained.entries) {
      testWidgets('${code.name} has its own message, and the inputs stay', (
        tester,
      ) async {
        final core = _AddingCore()
          ..answer = (_) => throw BridgeError(code: code, message: 'detail');
        await _open(tester, core);
        await _fill(tester, url: 'https://waha.example.com', name: 'Office');
        await _submit(tester);
        await tester.pumpAndSettle();
        expect(find.byType(AddServerDialog), findsOneWidget);
        expect(find.text(message), findsOneWidget);
        expect(find.text(_en.serversErrorOther(code.name)), findsNothing);
        expect(_text(tester, _urlKey), 'https://waha.example.com');
        expect(_text(tester, _nameKey), 'Office');
      });
    }

    testWidgets('anything else gets the generic message with the trace id', (
      tester,
    ) async {
      final core = _AddingCore()
        ..answer = (_) => throw const BridgeError(
          code: ErrorCode.server,
          message: 'the server did not accept the sessions request: 500',
          traceId: '4bf92f3577b34da6',
        );
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(find.text(_en.serversErrorOther('server')), findsOneWidget);
      expect(
        find.text(_en.serversErrorTraceId('4bf92f3577b34da6')),
        findsOneWidget,
      );
    });

    testWidgets('a failure that is not a BridgeError is the generic one', (
      tester,
    ) async {
      final core = _AddingCore()..answer = (_) => throw Exception('gone');
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(find.text(_en.serversErrorOther('internal')), findsOneWidget);
    });

    testWidgets('NeedsSessionName shows the Session name field, and the retry '
        'sends session_name', (tester) async {
      final core = _AddingCore()
        ..answer = (_) => throw const BridgeError(
          code: ErrorCode.needsSessionName,
          message: 'one session',
        );
      await _open(tester, core);
      await _fill(tester);
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(find.text(_en.serversErrorNeedsSessionName), findsOneWidget);
      expect(find.byKey(_sessionKey), findsOneWidget);
      expect(find.text(_en.serversSessionNameLabel), findsOneWidget);

      // The name is needed now.
      core.answer = (_) => fakeServer(id: 'added');
      await tester.enterText(find.byKey(_keyKey), 'secret-key');
      await _submit(tester);
      expect(find.text(_en.serversSessionNameRequired), findsOneWidget);
      expect(core.calls, hasLength(1));

      await tester.enterText(find.byKey(_sessionKey), 'sales');
      await tester.enterText(find.byKey(_keyKey), 'secret-key');
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(core.calls, hasLength(2));
      expect(core.calls.last.sessionName, 'sales');
      expect(core.calls.first.sessionName, isNull);
      expect(core.calls.last.requestId, isNot(core.calls.first.requestId));
      expect(find.byType(AddServerDialog), findsNothing);
    });
  });

  group('the http warning (R6)', () {
    testWidgets('shows for http:// to another host, live as it is typed', (
      tester,
    ) async {
      await _open(tester, _AddingCore());
      final warning = find.text(_en.serversHttpWarning('https'));
      expect(warning, findsNothing);
      await tester.enterText(find.byKey(_urlKey), 'http://192.168.1.20:3000');
      await tester.pump();
      expect(warning, findsOneWidget);
      await tester.enterText(find.byKey(_urlKey), 'http://localhost:3000');
      await tester.pump();
      expect(warning, findsNothing);
      await tester.enterText(find.byKey(_urlKey), 'https://192.168.1.20');
      await tester.pump();
      expect(warning, findsNothing);
    });
  });

  group('the key after submit (R7, AC4)', () {
    testWidgets('is cleared at once, while the probe runs', (tester) async {
      final core = _AddingCore();
      final answer = Completer<ServerDto>();
      core.answer = (_) => answer.future;
      await _open(tester, core);
      await _fill(tester, key: 'secret-key');
      await _submit(tester);
      expect(core.calls.single.apiKey, 'secret-key');
      expect(_text(tester, _keyKey), isEmpty);
      expect(find.text('secret-key'), findsNothing);
      answer.complete(fakeServer(id: 'added'));
      await tester.pumpAndSettle();
    });

    testWidgets('stays empty after a failure, while the other inputs stay', (
      tester,
    ) async {
      final core = _AddingCore()
        ..answer = (_) =>
            throw const BridgeError(code: ErrorCode.wrongKey, message: 'wrong');
      await _open(tester, core);
      await _fill(tester, key: 'secret-key', name: 'Office');
      await _submit(tester);
      await tester.pumpAndSettle();
      expect(_text(tester, _keyKey), isEmpty);
      expect(_text(tester, _nameKey), 'Office');
      // Not marked as missing until the next submit.
      expect(find.text(_en.serversKeyRequired), findsNothing);
    });

    testWidgets(
      'undo in the key field never brings the key back after a failure',
      (tester) async {
        final core = _AddingCore()
          ..answer = (_) => throw const BridgeError(
            code: ErrorCode.wrongKey,
            message: 'wrong',
          );
        await _open(tester, core);
        await tester.enterText(find.byKey(_urlKey), 'https://waha.example.com');
        await tester.enterText(find.byKey(_keyKey), 'secret-key');
        // The field's undo history keeps a value once it has stood for
        // 500 ms: the user moves on to the Name before submitting.
        await tester.pump(const Duration(milliseconds: 600));
        await tester.enterText(find.byKey(_nameKey), 'Office');
        await _submit(tester);
        await tester.pumpAndSettle();
        expect(core.calls, hasLength(1));

        await tester.tap(find.byKey(_keyKey));
        await tester.pump();
        await _undo(tester);
        await tester.pump(const Duration(milliseconds: 600));
        expect(_text(tester, _keyKey), isEmpty);
        expect(find.text('secret-key'), findsNothing);

        // Enter sends no key: there is none.
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pumpAndSettle();
        expect(core.calls, hasLength(1));
        expect(find.text(_en.serversKeyRequired), findsOneWidget);
      },
      variant: TargetPlatformVariant.desktop(),
    );
  });
}

/// Undo in the focused field, with the shortcut of the platform: Cmd+Z on
/// macOS, Ctrl+Z elsewhere.
Future<void> _undo(WidgetTester tester) async {
  final modifier = defaultTargetPlatform == TargetPlatform.macOS
      ? LogicalKeyboardKey.meta
      : LogicalKeyboardKey.control;
  await tester.sendKeyDownEvent(modifier);
  await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
  await tester.sendKeyUpEvent(modifier);
  await tester.pump();
}
