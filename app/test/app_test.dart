import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/theme/tokens.dart';

import 'support/switchloft_app.dart';

void main() {
  testWidgets('app is titled Switchloft (P0-04 R3)', (tester) async {
    await pumpSwitchloft(tester);

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.title, 'Switchloft');
  });

  testWidgets('routes with the router and has a light and a dark theme '
      '(M1-17 R1, R5)', (tester) async {
    final container = await pumpSwitchloft(tester);

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.routerConfig, same(container.read(routerProvider)));
    expect(app.theme?.extension<SwitchloftColors>(), SwitchloftColors.light);
    expect(app.darkTheme?.extension<SwitchloftColors>(), SwitchloftColors.dark);
  });
}
