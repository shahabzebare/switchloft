import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/avatars/avatar_demand.dart';
import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/avatar.dart';
import '../../../core/widgets/visible_rows.dart';
import '../../inbox/ui/session_color.dart';
import '../../thread/ui/text_bubble.dart';
import '../state/group_details.dart';
import '../state/group_members.dart';
import 'member_name.dart';

/// The height of one member row: the list's fixed `itemExtent`, so it never
/// measures a row.
const double groupMemberRowHeight = 56;

/// How many rows before the end of the loaded members the next page is
/// asked for.
const int _prefetchRows = 15;

/// A group's details drawer (spec M3-22; plan §5.3): the group's avatar,
/// subject, description with its links, member count, invite link and the
/// facts its settings say (R5), then its members, searchable, a click on one
/// opening their direct chat (R6, R7). It says when the account is no
/// longer a member (R8), and why there are no details when none are stored
/// (R9). Read-only: no admin actions (#112, #113).
class GroupDrawer extends ConsumerStatefulWidget {
  /// The drawer of [chat].
  const GroupDrawer({
    super.key,
    required this.chat,
    required this.onOpenChat,
    this.avatarPath,
    this.sessionColor,
    this.launchLink = launchLinkExternally,
  });

  /// The group.
  final ChatRef chat;

  /// Opens a member's direct chat (R7).
  final ValueChanged<ChatRef> onOpenChat;

  /// The group's avatar file, from its inbox row.
  final String? avatarPath;

  /// Its session's color, for the placeholders.
  final int? sessionColor;

  /// Opens a tapped link of the description.
  final LinkLauncher launchLink;

  @override
  ConsumerState<GroupDrawer> createState() => _GroupDrawerState();
}

class _GroupDrawerState extends ConsumerState<GroupDrawer> {
  /// Asks for the avatars of the members that show, with the inbox's (D7):
  /// read here, as `ref` can't be used in [dispose].
  late final AvatarDemand _avatars = ref.read(avatarDemandProvider);

  @override
  void initState() {
    super.initState();
    // Read now, for [dispose].
    _avatars;
  }

  @override
  void dispose() {
    // The drawer shows no member any more.
    _avatars.show(AvatarSource.groupMembers, const []);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final details = ref.watch(groupDetailsProvider(widget.chat));
    final Widget body = switch (details) {
      AsyncValue(:final value?) => _content(value),
      AsyncValue(:final error?) when error is BridgeError => const _Unavailable(
        reason: null,
      ),
      _ => const _Loading(),
    };
    return Semantics(
      key: const ValueKey('group-drawer'),
      label: context.l10n.groupDrawerLabel,
      container: true,
      explicitChildNodes: true,
      child: FocusTraversalGroup(child: body),
    );
  }

  Widget _content(GroupInfoDto info) {
    final reason = info.unavailable;
    if (reason != null) return _Unavailable(reason: reason);
    if (info.loading && _isEmpty(info)) return const _Loading();
    final colors = context.colors;
    return LayoutBuilder(
      builder: (context, constraints) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ConstrainedBox(
            constraints: BoxConstraints(maxHeight: constraints.maxHeight / 2),
            child: SingleChildScrollView(
              child: _Details(
                info: info,
                avatarPath: widget.avatarPath,
                tint: sessionColor(colors, widget.sessionColor),
                launchLink: widget.launchLink,
              ),
            ),
          ),
          Divider(height: 1, thickness: 1, color: colors.line),
          _Search(chat: widget.chat),
          Expanded(
            child: _MemberList(
              chat: widget.chat,
              tint: sessionColor(colors, widget.sessionColor),
              onOpenChat: widget.onOpenChat,
              onVisible: _showAvatars,
            ),
          ),
        ],
      ),
    );
  }

  /// Tells the core which members' avatars show now.
  void _showAvatars(List<ParticipantDto> members) {
    final chat = widget.chat;
    _avatars.show(AvatarSource.groupMembers, [
      for (final member in members)
        // Only a person's id names an avatar: anything else the core
        // would refuse, with the inbox's avatars in the same call.
        if (member.id.endsWith('@lid') || member.id.endsWith('@c.us'))
          ChatRef(
            serverId: chat.serverId,
            session: chat.session,
            chatId: member.id,
          ),
    ]);
  }
}

/// Whether nothing is stored about the group yet.
bool _isEmpty(GroupInfoDto info) =>
    info.subject == null &&
    info.description == null &&
    info.invite == null &&
    info.membersCanSendMessages == null &&
    info.membersCanAddNewMember == null &&
    info.newMembersApprovalRequired == null &&
    info.memberCount == 0;

/// The group's avatar, subject, member count, description, invite link
/// and the facts of its settings (R5), and that the account left it (R8).
class _Details extends StatelessWidget {
  const _Details({
    required this.info,
    required this.avatarPath,
    required this.tint,
    required this.launchLink,
  });

  final GroupInfoDto info;
  final String? avatarPath;
  final Color tint;
  final LinkLauncher launchLink;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final subject = info.subject;
    final description = info.description?.trim();
    final invite = info.invite;
    return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(16, 24, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Center(
            child: Avatar(
              name: subject ?? '',
              tint: tint,
              path: avatarPath,
              kind: AvatarKind.group,
              size: 72,
            ),
          ),
          const SizedBox(height: 12),
          if (subject != null)
            Text(
              subject,
              key: const ValueKey('group-subject'),
              textAlign: TextAlign.center,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: text.titleMedium?.copyWith(color: colors.ink),
            ),
          Text(
            l10n.groupMembersCount(info.memberCount),
            textAlign: TextAlign.center,
            style: text.bodySmall?.copyWith(color: colors.ink2),
          ),
          if (!info.isMember) ...[
            const SizedBox(height: 12),
            const _NoLongerMember(key: ValueKey('group-left')),
          ],
          if (description != null && description.isNotEmpty) ...[
            const SizedBox(height: 16),
            KeyedSubtree(
              key: const ValueKey('group-description'),
              child: TextBody(text: description, launchLink: launchLink),
            ),
          ],
          if (invite != null) ...[
            const SizedBox(height: 16),
            _Fact(
              icon: Icons.link,
              title: l10n.groupInviteLink,
              detail: SelectableText(
                invite,
                key: const ValueKey('group-invite'),
                textDirection: TextDirection.ltr,
                style: text.bodySmall?.copyWith(color: colors.accent),
              ),
            ),
          ],
          // GroupInfo's names are the inverse of what the facts say
          // (research contacts gotcha 10).
          if (info.membersCanSendMessages == false)
            _Fact(
              icon: Icons.campaign_outlined,
              title: l10n.groupOnlyAdminsSend,
            ),
          if (info.membersCanAddNewMember == false)
            _Fact(
              icon: Icons.person_add_disabled_outlined,
              title: l10n.groupOnlyAdminsAdd,
            ),
          if (info.newMembersApprovalRequired == true)
            _Fact(
              icon: Icons.how_to_reg_outlined,
              title: l10n.groupAdminsApprove,
            ),
        ],
      ),
    );
  }
}

/// A read-only line of the details: an icon and what it says.
class _Fact extends StatelessWidget {
  const _Fact({required this.icon, required this.title, this.detail});

  final IconData icon;
  final String title;
  final Widget? detail;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final detail = this.detail;
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(vertical: 6),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(icon, size: 20, color: colors.ink2),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  style: text.bodyMedium?.copyWith(color: colors.ink),
                ),
                ?detail,
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// "You're no longer a member" (R8).
class _NoLongerMember extends StatelessWidget {
  const _NoLongerMember({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 12,
        vertical: 8,
      ),
      decoration: BoxDecoration(
        color: colors.warnSoft,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Row(
        children: [
          Icon(Icons.info_outline, size: 18, color: colors.warn),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              context.l10n.groupNoLongerMember,
              style: Theme.of(context).textTheme.bodyMedium
                  ?.copyWith(color: colors.ink),
            ),
          ),
        ],
      ),
    );
  }
}

/// Nothing is stored yet, and the first refresh runs.
class _Loading extends StatelessWidget {
  const _Loading();

  @override
  Widget build(BuildContext context) => Center(
    child: CircularProgressIndicator(semanticsLabel: context.l10n.groupLoading),
  );
}

/// "Group details unavailable", and why (R9). [reason] is null when the
/// store itself failed.
class _Unavailable extends StatelessWidget {
  const _Unavailable({required this.reason});

  final GroupUnavailableDto? reason;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final why = switch (reason) {
      null => null,
      GroupUnavailableDto_NotSupported() => l10n.groupUnavailableNotSupported,
      GroupUnavailableDto_Network() => l10n.groupUnavailableNetwork,
      GroupUnavailableDto_Server(:final status?) => l10n.groupUnavailableServer(
        '$status',
      ),
      GroupUnavailableDto_Server() => l10n.groupUnavailableServerNoStatus,
    };
    return Center(
      child: Padding(
        padding: const EdgeInsetsDirectional.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.group_off_outlined, size: 40, color: colors.ink3),
            const SizedBox(height: 12),
            Text(
              l10n.groupUnavailable,
              key: const ValueKey('group-unavailable'),
              textAlign: TextAlign.center,
              style: text.titleMedium?.copyWith(color: colors.ink),
            ),
            if (why != null) ...[
              const SizedBox(height: 4),
              Text(
                why,
                textAlign: TextAlign.center,
                style: text.bodyMedium?.copyWith(color: colors.ink2),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// The member search (R6): the core filters after a pause.
class _Search extends ConsumerStatefulWidget {
  const _Search({required this.chat});

  final ChatRef chat;

  @override
  ConsumerState<_Search> createState() => _SearchState();
}

class _SearchState extends ConsumerState<_Search> {
  final TextEditingController _text = TextEditingController();

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsetsDirectional.fromSTEB(12, 12, 12, 8),
    child: TextField(
      key: const ValueKey('group-members-search'),
      controller: _text,
      onChanged: ref.read(groupMembersProvider(widget.chat).notifier).search,
      decoration: InputDecoration(
        isDense: true,
        hintText: context.l10n.groupMembersSearch,
        prefixIcon: const Icon(Icons.search, size: 20),
      ),
    ),
  );
}

/// The members (R6): a list of rows of a fixed height, keyed by id, which
/// loads the next page as the user nears the end and says which rows show.
class _MemberList extends ConsumerStatefulWidget {
  const _MemberList({
    required this.chat,
    required this.tint,
    required this.onOpenChat,
    required this.onVisible,
  });

  final ChatRef chat;
  final Color tint;
  final ValueChanged<ChatRef> onOpenChat;
  final ValueChanged<List<ParticipantDto>> onVisible;

  @override
  ConsumerState<_MemberList> createState() => _MemberListState();
}

class _MemberListState extends ConsumerState<_MemberList> {
  final ScrollController _scroll = ScrollController();
  bool _loadScheduled = false;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  GroupMembers get _controller =>
      ref.read(groupMembersProvider(widget.chat).notifier);

  /// Asks for the next page after this frame, once.
  void _loadMoreSoon() {
    if (_loadScheduled) return;
    _loadScheduled = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _loadScheduled = false;
      if (mounted) _controller.loadMore();
    });
  }

  @override
  Widget build(BuildContext context) {
    final state = ref.watch(groupMembersProvider(widget.chat));
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final members = state.members;
    if (state.loading && members.isEmpty) return const SizedBox.shrink();
    if (state.failed && members.isEmpty) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              l10n.groupMembersLoadFailed,
              style: text.bodyMedium?.copyWith(color: colors.ink2),
            ),
            TextButton(
              onPressed: _controller.reload,
              child: Text(l10n.inboxRetry),
            ),
          ],
        ),
      );
    }
    if (members.isEmpty) {
      return state.query.trim().isEmpty
          ? const SizedBox.shrink()
          : Center(
              child: Text(
                l10n.groupMembersNoMatch,
                style: text.bodyMedium?.copyWith(color: colors.ink2),
              ),
            );
    }
    final places = {
      for (final (index, member) in members.indexed) member.id: index,
    };
    return Semantics(
      label: l10n.groupMembersLabel,
      container: true,
      child: VisibleRows(
        controller: _scroll,
        itemExtent: groupMemberRowHeight,
        itemCount: members.length,
        rows: members,
        onVisible: (start, end) => widget.onVisible(
          members.sublist(start, end.clamp(start, members.length)),
        ),
        child: ListView.builder(
          key: const ValueKey('group-members-list'),
          controller: _scroll,
          itemExtent: groupMemberRowHeight,
          itemCount: members.length,
          findChildIndexCallback: (key) =>
              key is ValueKey<String> ? places[key.value.substring(7)] : null,
          itemBuilder: (context, index) {
            if (state.hasMore && index >= members.length - _prefetchRows) {
              _loadMoreSoon();
            }
            final member = members[index];
            return _MemberRow(
              key: ValueKey<String>('member-${member.id}'),
              member: member,
              tint: widget.tint,
              onOpenChat: widget.onOpenChat,
            );
          },
        ),
      ),
    );
  }
}

/// One member (R6, R7): their avatar, name, phone, "You" and role badge. A
/// click opens their direct chat; one without a chat says so instead.
class _MemberRow extends StatelessWidget {
  const _MemberRow({
    super.key,
    required this.member,
    required this.tint,
    required this.onOpenChat,
  });

  final ParticipantDto member;
  final Color tint;
  final ValueChanged<ChatRef> onOpenChat;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final name = memberDisplayName(member, l10n);
    final phone = memberPhone(member);
    final badge = switch (member.role) {
      GroupRoleDto.superAdmin => l10n.groupRoleOwner,
      GroupRoleDto.admin => l10n.groupRoleAdmin,
      GroupRoleDto.participant => null,
    };
    final row = Padding(
      padding: const EdgeInsetsDirectional.symmetric(horizontal: 12),
      child: Row(
        children: [
          Avatar(name: name, tint: tint, path: member.avatarPath, size: 36),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: text.bodyMedium?.copyWith(color: colors.ink),
                      ),
                    ),
                    if (member.isMe) ...[
                      const SizedBox(width: 6),
                      _Badge(text: l10n.groupMemberYou, strong: false),
                    ],
                  ],
                ),
                if (phone != null && phone != name)
                  Text(
                    phone,
                    maxLines: 1,
                    textDirection: TextDirection.ltr,
                    style: text.bodySmall?.copyWith(color: colors.ink2),
                  ),
              ],
            ),
          ),
          if (badge != null) ...[
            const SizedBox(width: 8),
            _Badge(text: badge, strong: true),
          ],
        ],
      ),
    );
    final chat = member.directChat;
    final label = [
      name,
      if (member.isMe) l10n.groupMemberYou,
      ?badge,
    ].join(', ');
    return Semantics(
      button: chat != null,
      label: label,
      excludeSemantics: true,
      child: chat != null
          ? InkWell(onTap: () => onOpenChat(chat), child: row)
          : Tooltip(message: l10n.groupMemberNoChat, child: row),
    );
  }
}

/// A small chip: a role, or "You".
class _Badge extends StatelessWidget {
  const _Badge({required this.text, required this.strong});

  final String text;

  /// A role: the accent's colors. "You": muted ones.
  final bool strong;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 6,
        vertical: 2,
      ),
      decoration: BoxDecoration(
        color: strong ? colors.accentSoft : colors.surface3,
        borderRadius: BorderRadius.circular(6),
      ),
      child: Text(
        text,
        maxLines: 1,
        style: Theme.of(context).textTheme.labelSmall
            ?.copyWith(color: strong ? colors.accent : colors.ink2),
      ),
    );
  }
}
