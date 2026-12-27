// The shell: the rail, its routes and its placeholders (spec M1-17, R1 to
// R3, AC1).
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/core/widgets/empty_state.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/features/servers/ui/servers_screen.dart';
import 'package:switchloft/features/sessions/ui/sessions_screen.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/ui/settings_screen.dart';

import '../../support/switchloft_app.dart';

/// The screen of each destination.
const _screens = {
  AppDestination.inbox: InboxPage,
  AppDestination.sessions: SessionsScreen,
  AppDestination.servers: ServersScreen,
  AppDestination.settings: SettingsScreen,
};

final _en = lookupAppLocalizations(const Locale('en'));

Finder _item(AppDestination destination) =>
    find.byKey(ValueKey<AppDestination>(destination));

/// The rail item that has the keyboard focus, if one has.
AppDestination? _focusedItem() {
  final context = FocusManager.instance.primaryFocus?.context;
  if (context is! Element) return null;
  AppDestination? found;
  bool look(Element element) {
    if (element.widget.key case ValueKey<AppDestination>(:final value)) {
      found = value;
    }
    return found == null;
  }

  if (look(context)) context.visitAncestorElements(look);
  return found;
}

void main() {
  testWidgets('/ lands on /inbox (R1, AC1)', (tester) async {
    final container = await pumpSwitchloft(tester);
    final router = container.read(routerProvider);
    expect(router.state.uri.path, '/inbox');
    expect(find.byType(InboxPage), findsOneWidget);

    router.go(AppDestination.servers.path);
    await tester.pumpAndSettle();
    router.go('/');
    await tester.pumpAndSettle();
    expect(router.state.uri.path, '/inbox');
    expect(find.byType(InboxPage), findsOneWidget);
  });

  testWidgets('the content sits in the shell, beside the rail (R1)', (
    tester,
  ) async {
    await pumpSwitchloft(tester);
    expect(find.byType(AppShell), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(AppShell),
        matching: find.byType(InboxPage),
      ),
      findsOneWidget,
    );
    final rail = tester.getRect(find.byKey(const ValueKey('rail')));
    final content = tester.getRect(find.byType(InboxPage));
    expect(rail.width, 64);
    expect(rail.right, lessThanOrEqualTo(content.left));
  });

  for (final destination in AppDestination.values) {
    testWidgets('the ${destination.name} item routes to its screen and '
        'shows as selected (R1, R2, AC1)', (tester) async {
      final container = await pumpSwitchloft(tester);
      // From another screen, so that each item really moves.
      container
          .read(routerProvider)
          .go(
            destination == AppDestination.sessions
                ? AppDestination.servers.path
                : AppDestination.sessions.path,
          );
      await tester.pumpAndSettle();

      await tester.tap(_item(destination));
      await tester.pumpAndSettle();

      expect(container.read(routerProvider).state.uri.path, destination.path);
      expect(find.byType(_screens[destination]!), findsOneWidget);
      for (final item in AppDestination.values) {
        expect(
          tester.getSemantics(_item(item)),
          isSemantics(isSelected: item == destination, isButton: true),
          reason: item.name,
        );
      }
    });
  }

  testWidgets('each item has its icon and tooltip; Settings is at the bottom '
      '(R2)', (tester) async {
    await pumpSwitchloft(tester);
    expect(
      find.byWidgetPredicate(
        (widget) => widget.key is ValueKey<AppDestination>,
      ),
      findsNWidgets(AppDestination.values.length),
    );
    for (final destination in AppDestination.values) {
      expect(
        find.descendant(of: _item(destination), matching: find.byType(Icon)),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: _item(destination),
          matching: find.byTooltip(destination.label(_en)),
        ),
        findsOneWidget,
        reason: destination.name,
      );
    }
    // Hidden until their milestones.
    expect(find.byTooltip('Status and channels'), findsNothing);
    expect(find.byTooltip('Event monitor'), findsNothing);

    final rail = tester.getRect(find.byKey(const ValueKey('rail')));
    final settings = tester.getRect(_item(AppDestination.settings));
    final servers = tester.getRect(_item(AppDestination.servers));
    expect(
      tester.getRect(_item(AppDestination.inbox)).top - rail.top,
      lessThan(24),
    );
    expect(rail.bottom - settings.bottom, lessThan(24));
    expect(settings.top - servers.bottom, greaterThan(rail.height / 2));
  });

  testWidgets('Tab reaches every rail item, in order (R2, AC1)', (
    tester,
  ) async {
    await pumpSwitchloft(tester);
    final reached = <AppDestination>[];
    for (var i = 0; i < 20; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      final item = _focusedItem();
      if (item != null && !reached.contains(item)) reached.add(item);
    }
    expect(reached, AppDestination.values);
  });

  testWidgets('Shift+Tab from a screen with nothing to focus reaches the '
      'rail, from its end (R2)', (tester) async {
    final container = await pumpSwitchloft(tester);
    // The inbox has chips and a list to focus since M3-09: the Sessions
    // placeholder has nothing.
    container.read(routerProvider).go(AppDestination.sessions.path);
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shift);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shift);
    await tester.pump();
    expect(_focusedItem(), AppDestination.settings);
  });

  testWidgets('a focused rail item opens with Enter (R2)', (tester) async {
    final container = await pumpSwitchloft(tester);
    for (var i = 0; i < 20 && _focusedItem() != AppDestination.servers; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(_focusedItem(), AppDestination.servers);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(
      container.read(routerProvider).state.uri.path,
      AppDestination.servers.path,
    );
  });

  testWidgets('a rail item shows a focus ring when focused by keyboard (R2)', (
    tester,
  ) async {
    await pumpSwitchloft(tester);
    // The inbox's chips and list come before the rail or after it (M3-09).
    for (var i = 0; i < 20 && _focusedItem() == null; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    final focused = _focusedItem()!;
    final button = tester.widget<IconButton>(
      find.descendant(of: _item(focused), matching: find.byType(IconButton)),
    );
    final side = button.style?.side?.resolve({WidgetState.focused});
    expect(side?.width, greaterThan(0));
    expect(button.style?.side?.resolve({}), anyOf(isNull, BorderSide.none));
  });

  group('the placeholders (R3)', () {
    // Settings has its sections since M1-19 (#39): settings_screen_test.
    final placeholders = AppDestination.values.where(
      (destination) => destination != AppDestination.settings,
    );
    for (final destination in placeholders) {
      testWidgets('${destination.name} shows an empty state', (tester) async {
        final container = await pumpSwitchloft(tester);
        container.read(routerProvider).go(destination.path);
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: find.byType(_screens[destination]!),
            matching: find.byType(EmptyState),
          ),
          findsOneWidget,
        );
      });
    }

    testWidgets('an empty state has a heading, a line and an icon', (
      tester,
    ) async {
      await pumpSwitchloft(tester);
      final state = tester.widget<EmptyState>(find.byType(EmptyState));
      expect(find.text(state.title), findsOneWidget);
      expect(find.text(state.message), findsOneWidget);
      // Its own icon: the rail may show the same one (M1-20's call to action
      // has the Servers item's icon).
      expect(
        find.descendant(
          of: find.byType(EmptyState),
          matching: find.byIcon(state.icon),
        ),
        findsOneWidget,
      );
      final heading = tester.widget<Text>(find.text(state.title));
      final context = tester.element(find.text(state.title));
      expect(
        DefaultTextStyle.of(context).style.merge(heading.style).fontFamily,
        'BricolageGrotesque',
      );
    });

    testWidgets('the inbox shows the wordmark and the tagline in the app '
        'language, in the theme fonts (R6; M1-18, R2)', (tester) async {
      final container = await pumpSwitchloft(tester);
      TextStyle styleOf(String key) {
        final finder = find.byKey(ValueKey(key));
        final text = tester.widget<Text>(finder);
        return DefaultTextStyle.of(tester.element(finder)).style
            .merge(text.style);
      }

      String textOf(String key) =>
          tester.widget<Text>(find.byKey(ValueKey(key))).data ?? '';

      expect(styleOf('wordmark').fontFamily, 'BricolageGrotesque');
      expect(styleOf('wordmark').fontWeight, FontWeight.w800);
      expect(textOf('tagline'), _en.tagline);
      expect(styleOf('tagline').fontFamily, 'Inter');
      // One tagline, in the app's language: the Arabic one comes with it.
      expect(find.byKey(const ValueKey('tagline-ar')), findsNothing);

      container.read(localeProvider.notifier).set(AppLanguage.ar);
      await tester.pumpAndSettle();
      expect(textOf('wordmark'), 'Switchloft');
      expect(
        textOf('tagline'),
        lookupAppLocalizations(const Locale('ar')).tagline,
      );
      // No family of its own: Inter has no Arabic, so the fallback draws it.
      final arabic = styleOf('tagline');
      expect(arabic.fontFamily, 'Inter');
      expect(arabic.fontFamilyFallback?.first, 'NotoSansArabic');
      expect(
        Directionality.of(
          tester.element(find.byKey(const ValueKey('tagline'))),
        ),
        TextDirection.rtl,
      );
    });
  });
}
