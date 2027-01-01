// The search panel and the in-chat search bar lay out without overflow in
// {light, dark} × {LTR, RTL}, on any OS (spec M3-21, AC5): the goldens of
// the same widgets are compared on Linux only.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/tokens.dart';

import '../../golden/golden_harness.dart';
import '../../support/search_presets.dart';

void main() {
  for (final variant in GoldenVariant.values) {
    for (final (name, size, build) in [
      (
        'the search panel',
        const Size(SwitchloftSizes.chatListPane, 640),
        presetSearchPanel,
      ),
      ('the in-chat search bar', const Size(640, 120), presetInChatSearchBar),
    ]) {
      testWidgets('$name lays out in ${variant.id}', (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(GoldenFrame(variant: variant, child: build()));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(find.byType(RichText), findsWidgets);
      });
    }
  }
}
