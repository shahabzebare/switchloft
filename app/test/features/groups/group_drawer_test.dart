// The group details drawer (spec M3-22): the details (R5), the members
// (R6, AC5), opening a member's chat (R7), leaving (R8), no details (R9),
// reading again on events (R4, D7) and the members' avatars (D7).
import 'package:flutter/gestures.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/widgets/visible_rows.dart';
import 'package:switchloft/features/groups/state/group_members.dart';
import 'package:switchloft/features/groups/ui/group_drawer.dart';

final _en = lookupAppLocalizations(const Locale('en'));

const _group = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '120363000000000001@g.us',
);

const _alexChat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '22222222222@c.us',
);

final _me = fakeMember(
  id: '100000000000001@lid',
  pushname: 'Me',
  role: GroupRoleDto.superAdmin,
  isMe: true,
);
final _alex = fakeMember(
  id: '100000000000022@lid',
  pn: '22222222222@c.us',
  name: 'Alex Rivera',
  role: GroupRoleDto.admin,
  directChat: _alexChat,
);
final _sara = fakeMember(
  id: '100000000000044@lid',
  pn: '44444444444@c.us',
  pushname: 'Sara',
);
final _unknown = fakeMember(id: '100000000000099@lid');

GroupInfoDto _info({
  bool isMember = true,
  bool? membersCanSendMessages = true,
  bool? membersCanAddNewMember = true,
  bool? newMembersApprovalRequired = false,
  String? invite = 'https://chat.whatsapp.com/MOCKINVITE0001',
}) => fakeGroupInfo(
  chat: _group,
  description: 'Plans at https://example.com/plan for the *team*.',
  invite: invite,
  membersCanSendMessages: membersCanSendMessages,
  membersCanAddNewMember: membersCanAddNewMember,
  newMembersApprovalRequired: newMembersApprovalRequired,
  memberCount: 4,
  isMember: isMember,
  meIsAdmin: true,
);

FakeCoreApi _core({GroupInfoDto? info}) => FakeCoreApi(
  groups: {_group: info ?? _info()},
  members: {
    _group: [_me, _alex, _sara, _unknown],
  },
);

/// The drawer on [core], 320 wide, as the Inbox screen shows it. What it
/// opens goes to [opened].
Future<void> _pump(
  WidgetTester tester,
  FakeCoreApi core, {
  List<ChatRef>? opened,
  List<Uri>? launched,
  bool show = true,
  bool settle = true,
}) async {
  tester.view.physicalSize = const Size(1000, 800);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [coreApiProvider.overrideWithValue(core)],
      child: MaterialApp(
        theme: switchloftTheme(Brightness.light),
        localizationsDelegates: appLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Scaffold(
          body: Align(
            alignment: AlignmentDirectional.topEnd,
            child: SizedBox(
              width: 320,
              child: show
                  ? GroupDrawer(
                      chat: _group,
                      onOpenChat: (chat) => opened?.add(chat),
                      launchLink: (uri) async {
                        launched?.add(uri);
                        return true;
                      },
                    )
                  : const SizedBox.shrink(),
            ),
          ),
        ),
      ),
    ),
  );
  if (settle) {
    await tester.pumpAndSettle();
  } else {
    await tester.pump();
    await tester.pump();
  }
}

Finder _member(String id) => find.byKey(ValueKey('member-$id'));

/// The plain text of every rich text, joined.
String _allText(WidgetTester tester) => tester
    .widgetList<RichText>(find.byType(RichText))
    .map((text) => text.text.toPlainText())
    .join('\n');

void main() {
  group('the details (R5)', () {
    testWidgets('the subject, the description with its link, the member '
        'count and the invite link', (tester) async {
      final launched = <Uri>[];
      await _pump(tester, _core(), launched: launched);
      expect(find.byKey(const ValueKey('group-drawer')), findsOneWidget);
      expect(find.text('Switchloft Team'), findsOneWidget);
      expect(find.text(_en.groupMembersCount(4)), findsOneWidget);
      expect(_allText(tester), contains('Plans at https://example.com/plan'));
      expect(find.text(_en.groupInviteLink), findsOneWidget);
      expect(
        find.text('https://chat.whatsapp.com/MOCKINVITE0001'),
        findsOneWidget,
      );

      final description = find.byKey(const ValueKey('group-description'));
      final text = tester.widget<RichText>(
        find.descendant(of: description, matching: find.byType(RichText)),
      );
      TapGestureRecognizer? link;
      text.text.visitChildren((span) {
        if (span is TextSpan && span.recognizer is TapGestureRecognizer) {
          link = span.recognizer! as TapGestureRecognizer;
        }
        return true;
      });
      link!.onTap!();
      expect(launched, [Uri.parse('https://example.com/plan')]);
    });

    testWidgets('no invite link row without a link', (tester) async {
      await _pump(tester, _core(info: _info(invite: null)));
      expect(find.text(_en.groupInviteLink), findsNothing);
    });

    testWidgets('each fact shows only when it applies, by GroupInfo\'s '
        'inverted names', (tester) async {
      final cases = [
        // (can send, can add, approval) → the three facts shown
        ((true, true, false), (false, false, false)),
        ((false, true, false), (true, false, false)),
        ((true, false, false), (false, true, false)),
        ((true, true, true), (false, false, true)),
        ((null, null, null), (false, false, false)),
        ((false, false, true), (true, true, true)),
      ];
      for (final ((send, add, approval), (onlySend, onlyAdd, approve))
          in cases) {
        await _pump(
          tester,
          _core(
            info: _info(
              membersCanSendMessages: send,
              membersCanAddNewMember: add,
              newMembersApprovalRequired: approval,
            ),
          ),
        );
        final reason = '($send, $add, $approval)';
        expect(
          find.text(_en.groupOnlyAdminsSend),
          onlySend ? findsOneWidget : findsNothing,
          reason: reason,
        );
        expect(
          find.text(_en.groupOnlyAdminsAdd),
          onlyAdd ? findsOneWidget : findsNothing,
          reason: reason,
        );
        expect(
          find.text(_en.groupAdminsApprove),
          approve ? findsOneWidget : findsNothing,
          reason: reason,
        );
      }
    });
  });

  group('the members (R6, AC5)', () {
    testWidgets('admins first as the core sorts them, with their badges, '
        '"You", the phone, and a display name for each', (tester) async {
      await _pump(tester, _core());
      for (final member in [_me, _alex, _sara, _unknown]) {
        expect(_member(member.id), findsOneWidget, reason: member.id);
      }
      Finder inRow(ParticipantDto member, Finder finder) =>
          find.descendant(of: _member(member.id), matching: finder);
      expect(inRow(_me, find.text(_en.groupMemberYou)), findsOneWidget);
      expect(inRow(_me, find.text(_en.groupRoleOwner)), findsOneWidget);
      expect(inRow(_me, find.text('~Me')), findsOneWidget);
      expect(inRow(_alex, find.text('Alex Rivera')), findsOneWidget);
      expect(inRow(_alex, find.text(_en.groupRoleAdmin)), findsOneWidget);
      expect(inRow(_alex, find.text('+22222222222')), findsOneWidget);
      expect(inRow(_sara, find.text('~Sara')), findsOneWidget);
      expect(inRow(_sara, find.text('+44444444444')), findsOneWidget);
      expect(inRow(_sara, find.text(_en.groupRoleAdmin)), findsNothing);
      expect(inRow(_unknown, find.text('…0099')), findsOneWidget);
      expect(find.text(_en.groupMemberYou), findsOneWidget, reason: 'once');
      final top = [
        for (final member in [_me, _alex, _sara, _unknown])
          tester.getTopLeft(_member(member.id)).dy,
      ];
      expect(top, orderedEquals([...top]..sort()), reason: 'in order');
    });

    testWidgets('"You" shows for the own entry known only by its @lid', (
      tester,
    ) async {
      final onlyLid = fakeMember(
        id: '100000000000001@lid',
        role: GroupRoleDto.admin,
        isMe: true,
      );
      final core = FakeCoreApi(
        groups: {_group: _info()},
        members: {
          _group: [onlyLid, _sara],
        },
      );
      await _pump(tester, core);
      expect(
        find.descendant(
          of: _member(onlyLid.id),
          matching: find.text(_en.groupMemberYou),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: _member(_sara.id),
          matching: find.text(_en.groupMemberYou),
        ),
        findsNothing,
      );
    });

    testWidgets('the search filters through the core after a pause', (
      tester,
    ) async {
      final core = _core();
      await _pump(tester, core);
      final calls = core.groupParticipantsCalls.length;
      await tester.enterText(
        find.byKey(const ValueKey('group-members-search')),
        'sara',
      );
      await tester.pump(
        groupMembersSearchDebounce - const Duration(milliseconds: 1),
      );
      expect(core.groupParticipantsCalls, hasLength(calls), reason: 'waits');
      await tester.pump(const Duration(milliseconds: 2));
      await tester.pumpAndSettle();
      expect(core.groupParticipantsCalls.last.query, 'sara');
      expect(_member(_sara.id), findsOneWidget);
      for (final gone in [_me, _alex, _unknown]) {
        expect(_member(gone.id), findsNothing, reason: gone.id);
      }

      await tester.enterText(
        find.byKey(const ValueKey('group-members-search')),
        'nobody',
      );
      await tester.pump(groupMembersSearchDebounce);
      await tester.pumpAndSettle();
      expect(find.text(_en.groupMembersNoMatch), findsOneWidget);
    });

    testWidgets('clicking a member with a chat opens it (R7); one without '
        'says why and opens nothing', (tester) async {
      final opened = <ChatRef>[];
      await _pump(tester, _core(), opened: opened);
      await tester.tap(_member(_alex.id));
      await tester.pump();
      expect(opened, [_alexChat]);

      await tester.tap(_member(_sara.id));
      await tester.pump();
      expect(opened, [_alexChat], reason: 'no chat with Sara');
      expect(
        find.descendant(
          of: _member(_sara.id),
          matching: find.byWidgetPredicate(
            (widget) =>
                widget is Tooltip && widget.message == _en.groupMemberNoChat,
          ),
        ),
        findsOneWidget,
      );
    });
  });

  group('R8, R9', () {
    testWidgets('after leaving, the drawer says so', (tester) async {
      await _pump(tester, _core(info: _info(isMember: false)));
      expect(find.text(_en.groupNoLongerMember), findsOneWidget);
      expect(find.text('Switchloft Team'), findsOneWidget, reason: 'cached');
    });

    testWidgets('with nothing cached and a failed refresh, it says why', (
      tester,
    ) async {
      for (final (reason, text) in [
        (
          const GroupUnavailableDto.notSupported(),
          _en.groupUnavailableNotSupported,
        ),
        (const GroupUnavailableDto.network(), _en.groupUnavailableNetwork),
        (
          const GroupUnavailableDto.server(status: 500),
          _en.groupUnavailableServer('500'),
        ),
        (
          const GroupUnavailableDto.server(),
          _en.groupUnavailableServerNoStatus,
        ),
      ]) {
        final info = fakeGroupInfo(
          chat: _group,
          subject: null,
          unavailable: reason,
        );
        await _pump(tester, FakeCoreApi(groups: {_group: info}));
        expect(find.text(_en.groupUnavailable), findsOneWidget);
        expect(find.text(text), findsOneWidget);
      }
    });

    testWidgets('while the first refresh runs, it shows that it loads', (
      tester,
    ) async {
      final info = fakeGroupInfo(chat: _group, subject: null, loading: true);
      await _pump(tester, FakeCoreApi(groups: {_group: info}), settle: false);
      expect(find.bySemanticsLabel(_en.groupLoading), findsOneWidget);
      expect(find.text(_en.groupUnavailable), findsNothing);
    });
  });

  group('reading again (R4, D7)', () {
    testWidgets("the group's chat changing reads the details and members "
        'again', (tester) async {
      final core = _core();
      await _pump(tester, core);
      core.groups[_group] = fakeGroupInfo(
        chat: _group,
        subject: 'Renamed',
        memberCount: 4,
      );
      core.push([const UiEvent.chatChanged(chat: _group, lastTs: 1, pk: 3)]);
      await tester.pumpAndSettle();
      expect(find.text('Renamed'), findsOneWidget);
    });

    testWidgets('a new avatar of a member reads the members again; of '
        'someone else, nothing', (tester) async {
      final core = _core();
      await _pump(tester, core);
      final calls = core.groupParticipantsCalls.length;
      const session = SessionRef(serverId: 'server-1', name: 'default');
      core.push([
        const UiEvent.contactAvatars(
          session: session,
          ids: ['15559999999@c.us'],
        ),
      ]);
      await tester.pumpAndSettle();
      expect(core.groupParticipantsCalls, hasLength(calls));
      core.members[_group] = [
        _me,
        _alex,
        fakeMember(
          id: _sara.id,
          pn: _sara.pn,
          pushname: 'Sara',
          avatarPath: '/cache/sara.jpg',
        ),
        _unknown,
      ];
      core.push([
        const UiEvent.contactAvatars(
          session: session,
          ids: ['44444444444@c.us'],
        ),
      ]);
      await tester.pumpAndSettle();
      expect(core.groupParticipantsCalls, hasLength(calls + 1));
    });

    testWidgets('the members that show ask for their avatars, with the '
        "inbox's, and closing the drawer drops them", (tester) async {
      final core = _core();
      await _pump(tester, core);
      await tester.pump(visibleRowsSettle);
      ChatRef ref(ParticipantDto member) =>
          ChatRef(serverId: 'server-1', session: 'default', chatId: member.id);
      expect(core.ensureAvatarsCalls.last, [
        for (final member in [_me, _alex, _sara, _unknown]) ref(member),
      ]);
      await _pump(tester, core, show: false);
      expect(core.ensureAvatarsCalls.last, isEmpty);
    });
  });

  group('AC4 on this OS', () {
    // The goldens render on Linux only; here each of their states lays out
    // in 320 × 760, both ways and in both themes, with nothing overflowing.
    final states = {
      'admin': (_info(membersCanSendMessages: false), GroupRoleDto.admin),
      'member': (_info(), GroupRoleDto.participant),
      'left': (_info(isMember: false), GroupRoleDto.participant),
    };
    for (final brightness in Brightness.values) {
      for (final locale in const [Locale('en'), Locale('ar')]) {
        for (final MapEntry(key: name, value: (info, role)) in states.entries) {
          testWidgets('$name, ${brightness.name}, ${locale.languageCode}', (
            tester,
          ) async {
            tester.view.physicalSize = const Size(320, 760);
            tester.view.devicePixelRatio = 1;
            addTearDown(tester.view.reset);
            final core = FakeCoreApi(
              groups: {_group: info},
              members: {
                _group: [
                  _alex,
                  fakeMember(
                    id: _me.id,
                    pushname: 'Sam',
                    role: role,
                    isMe: true,
                  ),
                  _sara,
                  _unknown,
                ],
              },
            );
            await tester.pumpWidget(
              ProviderScope(
                overrides: [coreApiProvider.overrideWithValue(core)],
                child: MaterialApp(
                  theme: switchloftTheme(brightness),
                  locale: locale,
                  localizationsDelegates: appLocalizationsDelegates,
                  supportedLocales: AppLocalizations.supportedLocales,
                  home: Scaffold(
                    body: GroupDrawer(chat: _group, onOpenChat: (_) {}),
                  ),
                ),
              ),
            );
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            expect(_member(_sara.id), findsOneWidget);
          });
        }
      }
    }
  });
}
