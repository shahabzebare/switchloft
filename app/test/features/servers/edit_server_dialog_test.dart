// Editing a server (spec M1-20, R7): rename, a new URL, and an empty
// "Replace key" field that is cleared after every submit. The stored key
// is never shown.
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/features/servers/ui/edit_server_dialog.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

const _nameKey = ValueKey('edit-server-name');
const _urlKey = ValueKey('edit-server-url');
const _keyKey = ValueKey('edit-server-key');
const _submitKey = ValueKey('edit-server-submit');

/// Keeps each update_server call.
class _UpdatingCore extends FakeCoreApi {
  _UpdatingCore() : super(servers: [fakeServer()]);

  final List<ServerPatchInput> patches = [];

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) {
    patches.add(patch);
    return super.updateServer(id, patch);
  }
}

TextField _field(WidgetTester tester, Key key) =>
    tester.widget<TextField>(find.byKey(key));

String _text(WidgetTester tester, Key key) =>
    _field(tester, key).controller!.text;

Future<void> _open(WidgetTester tester, FakeCoreApi core) async {
  final container = await pumpSwitchloft(tester, core: core);
  container.read(routerProvider).go(AppDestination.servers.path);
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('server-card-server-1')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('server-edit')));
  await tester.pumpAndSettle();
  expect(find.byType(EditServerDialog), findsOneWidget);
}

Future<void> _save(WidgetTester tester) async {
  await tester.tap(find.byKey(_submitKey));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('offers the name, the URL and an empty, obscured Replace key '
      'field', (tester) async {
    await _open(tester, _UpdatingCore());
    expect(find.text(_en.serversEditTitle), findsOneWidget);
    expect(_text(tester, _nameKey), 'Office');
    expect(_text(tester, _urlKey), 'https://waha.example.com');
    expect(_text(tester, _keyKey), isEmpty);
    expect(_field(tester, _keyKey).obscureText, isTrue);
    expect(find.text(_en.serversReplaceKeyLabel), findsOneWidget);
    expect(find.text(_en.serversReplaceKeyHelper), findsOneWidget);
  });

  testWidgets('a rename sends only the name', (tester) async {
    final core = _UpdatingCore();
    await _open(tester, core);
    await tester.enterText(find.byKey(_nameKey), 'Head office');
    await _save(tester);
    expect(core.patches, hasLength(1));
    final patch = core.patches.single;
    expect(patch.name, 'Head office');
    expect(patch.baseUrl, isNull);
    expect(patch.apiKey, isNull);
    expect(find.byType(EditServerDialog), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('server-card-server-1')),
        matching: find.text('Head office'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('a new URL and a new key are sent as typed', (tester) async {
    final core = _UpdatingCore();
    await _open(tester, core);
    await tester.enterText(find.byKey(_urlKey), 'https://new.example.com');
    await tester.enterText(find.byKey(_keyKey), 'new-key');
    await _save(tester);
    final patch = core.patches.single;
    expect(patch.name, isNull);
    expect(patch.baseUrl, 'https://new.example.com');
    expect(patch.apiKey, 'new-key');
  });

  testWidgets('nothing changed closes it and calls nothing', (tester) async {
    final core = _UpdatingCore();
    await _open(tester, core);
    await _save(tester);
    expect(core.patches, isEmpty);
    expect(find.byType(EditServerDialog), findsNothing);
  });

  testWidgets('the key field is empty after a submit that failed, and the '
      'error is explained', (tester) async {
    final core = _UpdatingCore();
    await _open(tester, core);
    core.nextError = const BridgeError(
      code: ErrorCode.wrongKey,
      message: 'wrong',
    );
    await tester.enterText(find.byKey(_keyKey), 'new-key');
    await _save(tester);
    expect(find.byType(EditServerDialog), findsOneWidget);
    expect(_text(tester, _keyKey), isEmpty);
    expect(find.text('new-key'), findsNothing);
    expect(
      find.text(_en.serversErrorWrongKey('WAHA_API_KEY', '.env')),
      findsOneWidget,
    );
  });

  testWidgets(
    'undo in the Replace key field never brings the key back after a failure',
    (tester) async {
      final core = _UpdatingCore();
      await _open(tester, core);
      core.nextError = const BridgeError(
        code: ErrorCode.wrongKey,
        message: 'wrong',
      );
      await tester.enterText(find.byKey(_keyKey), 'new-key');
      // The field's undo history keeps a value once it has stood for 500 ms.
      await tester.pump(const Duration(milliseconds: 600));
      await _save(tester);
      expect(core.patches.single.apiKey, 'new-key');
      expect(find.byType(EditServerDialog), findsOneWidget);

      await tester.tap(find.byKey(_keyKey));
      await tester.pump();
      final modifier = defaultTargetPlatform == TargetPlatform.macOS
          ? LogicalKeyboardKey.meta
          : LogicalKeyboardKey.control;
      await tester.sendKeyDownEvent(modifier);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
      await tester.sendKeyUpEvent(modifier);
      await tester.pump(const Duration(milliseconds: 600));
      expect(_text(tester, _keyKey), isEmpty);
      expect(find.text('new-key'), findsNothing);

      // A second save sends no key: there is none.
      await _save(tester);
      expect(core.patches, hasLength(1));
    },
    variant: TargetPlatformVariant.desktop(),
  );

  testWidgets('KeyMissing asks for the key under Replace key', (tester) async {
    final core = _UpdatingCore();
    await _open(tester, core);
    core.nextError = const BridgeError(
      code: ErrorCode.keyMissing,
      message: 'no key',
    );
    await tester.enterText(find.byKey(_urlKey), 'https://new.example.com');
    await _save(tester);
    expect(find.text(_en.serversErrorKeyMissing), findsOneWidget);
    expect(_text(tester, _urlKey), 'https://new.example.com');
  });

  testWidgets('a new http:// URL to another host shows the warning (R6)', (
    tester,
  ) async {
    await _open(tester, _UpdatingCore());
    await tester.enterText(find.byKey(_urlKey), 'http://10.0.0.5:3000');
    await tester.pump();
    expect(find.text(_en.serversHttpWarning('https')), findsOneWidget);
  });
}
