// The inbox's filter and the query it makes (spec M3-09, R5).
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/features/inbox/state/inbox_filter.dart';

import '../../support/inbox_queries.dart';

const _office = SessionRef(serverId: 'server-1', name: 'default');
const _home = SessionRef(serverId: 'server-1', name: 'home');
const _shop = SessionRef(serverId: 'server-0', name: 'shop');

void main() {
  test('each view is its query', () {
    const cursor = Cursor(value: 'c1:5:1');
    String query(InboxView view, {String? labelId}) => describeQuery(
      InboxFilter(
        view: view,
        labelId: labelId,
      ).query(cursor: cursor, limit: 50),
    );
    String expected({
      bool unread = false,
      bool groups = false,
      String? label,
      bool archived = false,
    }) => describeQuery(
      InboxQuery(
        sessions: const [],
        unreadOnly: unread,
        groupsOnly: groups,
        labelId: label,
        archived: archived,
        cursor: cursor,
        limit: 50,
      ),
    );
    expect(query(InboxView.all), expected());
    expect(query(InboxView.unread), expected(unread: true));
    expect(query(InboxView.groups), expected(groups: true));
    expect(query(InboxView.labels, labelId: '7'), expected(label: '7'));
    expect(query(InboxView.archived), expected(archived: true));
    expect(
      query(InboxView.all, labelId: '7'),
      expected(),
      reason: 'a label counts only in its view',
    );
  });

  test('sessions toggle, and go in one order', () {
    final filter = const InboxFilter()
        .toggleSession(_office)
        .toggleSession(_shop)
        .toggleSession(_home)
        .toggleSession(_home);
    expect(filter.sessions, {_office, _shop});
    expect(filter.query(limit: 1).sessions, [_shop, _office]);
    expect(filter.withView(InboxView.unread).sessions, {_office, _shop});
  });

  test('two filters with the same choices are equal', () {
    final a = const InboxFilter().toggleSession(_office).toggleSession(_home);
    final b = const InboxFilter().toggleSession(_home).toggleSession(_office);
    expect(a, b);
    expect(a.hashCode, b.hashCode);
    expect(a, isNot(a.withView(InboxView.groups)));
  });
}
