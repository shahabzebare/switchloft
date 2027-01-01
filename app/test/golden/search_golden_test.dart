@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/tokens.dart';

import '../support/search_presets.dart';
import 'golden_harness.dart';

// The search panel (spec M3-21, R5, R7, AC5): the field, the session
// chips, the sender and dates, the line that only stored messages are
// searched, and English and Arabic hits grouped by chat with their
// highlights; and the in-chat search bar (R6) with its counter. In
// {light, dark} × {LTR, RTL}. Made and compared on Linux only: CI's Linux
// job compares them, and CI's manual run with update_goldens makes them.

void main() {
  goldenMatrix(
    'search_panel',
    (_) => presetSearchPanel(),
    size: const Size(SwitchloftSizes.chatListPane, 640),
  );
  goldenMatrix(
    'in_chat_search_bar',
    (_) => presetInChatSearchBar(),
    size: const Size(640, 120),
  );
}
