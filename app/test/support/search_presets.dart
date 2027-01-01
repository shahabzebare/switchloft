// The search panel and the in-chat search bar with results in them (spec
// M3-21), for the golden tests and the layout checks: English and Arabic
// hits in two chats of two sessions, with highlights.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/ui/search_panel.dart';
import 'package:switchloft/features/search/state/global_search.dart';
import 'package:switchloft/features/search/state/in_chat_search.dart';
import 'package:switchloft/features/thread/ui/in_chat_search.dart';

/// Friday, 25 December 2026, 15:30, local time.
final presetNow = DateTime(2026, 12, 25, 15, 30);

int _at(int day, int hour, int minute) =>
    DateTime(2026, 12, day, hour, minute).millisecondsSinceEpoch ~/ 1000;

/// The chat the in-chat bar searches.
const presetChat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

/// The hits: two in an English chat, two in an Arabic group of another
/// session, newest first.
final presetHits = [
  fakeSearchHit(
    pk: 1,
    ts: _at(25, 14, 5),
    text: 'Lunch at the new café? I booked a table for one',
    highlight: 'café',
    chatName: 'Layla Hassan',
    senderName: 'Layla Hassan',
  ),
  fakeSearchHit(
    pk: 2,
    ts: _at(24, 9, 40),
    text: 'قال مُحَمَّدٌ إن الاجتماع في المقهى غداً',
    highlight: 'المقهى',
    chatId: '120363000000000001@g.us',
    chatName: 'فريق العمل',
    session: 'home',
    sessionColor: 2,
    senderName: 'مُحَمَّد',
  ),
  fakeSearchHit(
    pk: 3,
    ts: _at(22, 18, 0),
    text: '…and then we went to the café near the station…',
    highlight: 'café',
    chatName: 'Layla Hassan',
    senderName: 'Me',
  ),
  fakeSearchHit(
    pk: 4,
    ts: _at(12, 11, 15),
    text: 'المقهى مغلق اليوم',
    highlight: 'المقهى',
    chatId: '120363000000000001@g.us',
    chatName: 'فريق العمل',
    session: 'home',
    sessionColor: 2,
    senderName: 'ليلى',
  ),
];

class _PresetSearch extends GlobalSearch {
  @override
  GlobalSearchState build() => GlobalSearchState(
    open: true,
    text: 'café',
    hits: presetHits,
    total: presetHits.length,
    filters: SearchFilters(
      sessions: {const SessionRef(serverId: 'server-1', name: 'default')},
    ),
  );
}

class _PresetBar extends InChatSearch {
  @override
  InChatSearchState build(ChatRef chat) => InChatSearchState(
    open: true,
    text: 'café',
    hits: presetHits,
    total: 15,
    index: 1,
  );
}

/// [child] with the providers both presets read.
Widget _scope(Widget child) => ProviderScope(
  overrides: [
    coreApiProvider.overrideWithValue(
      FakeCoreApi(
        sessions: [
          fakeSession(),
          fakeSession(name: 'home', color: 2),
        ],
      ),
    ),
    inboxClockProvider.overrideWithValue(() => presetNow),
    globalSearchProvider.overrideWith(_PresetSearch.new),
    inChatSearchProvider.overrideWith2((_) => _PresetBar()),
  ],
  child: child,
);

/// The search panel with [presetHits], as wide as the chat list pane.
Widget presetSearchPanel() => _scope(const SearchPanel());

/// The in-chat search bar over an empty thread, showing the second of 15
/// hits.
Widget presetInChatSearchBar() =>
    _scope(const InChatSearchScope(chat: presetChat, child: SizedBox.expand()));
