@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/groups/ui/group_drawer.dart';

import 'golden_harness.dart';

// The group details drawer (spec M3-22, AC4): as an admin, as a member,
// after leaving, and when no details are there, in {light, dark} × {LTR,
// RTL}. Made and compared on Linux only: CI's Linux job compares them, and
// CI's manual run with update_goldens makes them.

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

/// The members, as the core sorts them: the owner, an admin, then the
/// rest by name. [me] is the account's entry and its role.
List<ParticipantDto> _members({required GroupRoleDto me}) => [
  fakeMember(
    id: '100000000000011@lid',
    pn: '11111111111@c.us',
    name: 'Layla Hassan',
    role: GroupRoleDto.superAdmin,
  ),
  fakeMember(
    id: '100000000000022@lid',
    pn: '22222222222@c.us',
    name: 'Alex Rivera',
    role: GroupRoleDto.admin,
    directChat: _alexChat,
  ),
  fakeMember(id: '100000000000001@lid', pushname: 'Sam', role: me, isMe: true),
  fakeMember(
    id: '100000000000044@lid',
    pn: '44444444444@c.us',
    pushname: 'سارة',
  ),
  fakeMember(id: '100000000004521@lid'),
];

GroupInfoDto _info({required bool admin, bool isMember = true}) =>
    fakeGroupInfo(
      chat: _group,
      description:
          'Planning and updates for the team.\n'
          'Agenda: https://example.com/agenda — *every Monday*.',
      invite: 'https://chat.whatsapp.com/MOCKINVITE0001',
      membersCanSendMessages: admin,
      membersCanAddNewMember: false,
      newMembersApprovalRequired: true,
      memberCount: 5,
      isMember: isMember,
      meIsAdmin: admin,
    );

Widget _drawer(GroupInfoDto info, List<ParticipantDto> members) =>
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(
          FakeCoreApi(groups: {_group: info}, members: {_group: members}),
        ),
      ],
      child: Align(
        alignment: AlignmentDirectional.topStart,
        child: SizedBox(
          width: 320,
          child: GroupDrawer(chat: _group, onOpenChat: (_) {}),
        ),
      ),
    );

void main() {
  const size = Size(320, 760);
  goldenMatrix(
    'group_drawer_admin',
    (_) => _drawer(_info(admin: true), _members(me: GroupRoleDto.admin)),
    size: size,
  );
  goldenMatrix(
    'group_drawer_member',
    (_) => _drawer(_info(admin: false), _members(me: GroupRoleDto.participant)),
    size: size,
  );
  goldenMatrix(
    'group_drawer_left',
    (_) => _drawer(
      _info(admin: false, isMember: false),
      _members(me: GroupRoleDto.participant),
    ),
    size: size,
  );
  goldenMatrix(
    'group_drawer_unavailable',
    (_) => _drawer(
      fakeGroupInfo(
        chat: _group,
        subject: null,
        unavailable: const GroupUnavailableDto.notSupported(),
      ),
      const [],
    ),
    size: size,
  );
}
