// The avatar (spec M3-17, R8): the picture from its file, decoded at the
// size it is drawn, or a placeholder with the name's initials, or an icon.
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/widgets/avatar.dart';

Future<void> _pump(WidgetTester tester, Widget avatar) async {
  await tester.pumpWidget(
    MaterialApp(
      theme: switchloftTheme(Brightness.light),
      localizationsDelegates: appLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      home: Scaffold(body: Center(child: avatar)),
    ),
  );
}

void main() {
  group('initials (R8)', () {
    test('the first grapheme of each of the first two words', () {
      expect(avatarInitials('Lina Haddad'), 'LH');
      expect(avatarInitials('omar'), 'O');
      expect(avatarInitials('Ana Maria Lopez'), 'AM');
      expect(avatarInitials('  émile   zola  '), 'ÉZ');
    });

    test('Arabic names have Arabic initials', () {
      expect(avatarInitials('سارة أحمد'), 'سأ');
      expect(avatarInitials('محمد'), 'م');
    });

    test('an emoji stands for its word, whole', () {
      expect(avatarInitials('🎉 Party crew'), '🎉P');
      expect(avatarInitials('👨‍👩‍👧 Home'), '👨‍👩‍👧H');
    });

    test('a phone number, or nothing, has none', () {
      expect(avatarInitials('+1 555 0100'), '');
      expect(avatarInitials('15550100'), '');
      expect(avatarInitials(''), '');
    });
  });

  group('the placeholder (R8)', () {
    testWidgets('a person has initials, on the tint', (tester) async {
      await _pump(
        tester,
        const Avatar(name: 'Lina Haddad', tint: Colors.purple),
      );
      expect(find.text('LH'), findsOneWidget);
      expect(find.byType(Image), findsNothing);
    });

    testWidgets("the initials keep the name's own direction in either "
        'window', (tester) async {
      for (final window in TextDirection.values) {
        await _pump(
          tester,
          Directionality(
            textDirection: window,
            child: const Column(
              children: [
                Avatar(name: '🎉 Party crew', tint: Colors.orange),
                Avatar(name: 'سارة أحمد', tint: Colors.pink),
              ],
            ),
          ),
        );
        expect(
          tester.widget<Text>(find.text('🎉P')).textDirection,
          TextDirection.ltr,
          reason: '$window',
        );
        expect(
          tester.widget<Text>(find.text('سأ')).textDirection,
          TextDirection.rtl,
          reason: '$window',
        );
      }
    });

    testWidgets('a person without initials has a person icon', (tester) async {
      await _pump(tester, const Avatar(name: '+1 555 0100', tint: Colors.red));
      expect(find.byIcon(Icons.person_outline), findsOneWidget);
    });

    testWidgets('a group has a group icon, whatever its name', (tester) async {
      await _pump(
        tester,
        const Avatar(
          name: 'Family',
          tint: Colors.green,
          kind: AvatarKind.group,
        ),
      );
      expect(find.byIcon(Icons.group_outlined), findsOneWidget);
      expect(find.text('F'), findsNothing);
    });
  });

  group('the picture (R4)', () {
    testWidgets('a path shows the file, decoded at the size it is drawn', (
      tester,
    ) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      final path = '${Directory.systemTemp.path}/switchloft-avatar-test.jpg';
      await _pump(
        tester,
        Avatar(name: 'Lina Haddad', tint: Colors.purple, path: path),
      );
      final image = tester.widget<Image>(find.byType(Image));
      expect(image.width, 44);
      final provider = image.image as ResizeImage;
      expect(provider.width, 88);
      expect((provider.imageProvider as FileImage).file.path, path);
      expect(find.text('LH'), findsNothing);
    });

    testWidgets('a file that is gone shows the placeholder', (tester) async {
      final path = '${Directory.systemTemp.path}/switchloft-no-such-file.jpg';
      await _pump(
        tester,
        Avatar(name: 'Lina Haddad', tint: Colors.purple, path: path),
      );
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pumpAndSettle();
      expect(find.text('LH'), findsOneWidget);
    });
  });
}
