// Sample chats for the inbox's integration tests (spec M3-09, AC5, AC6).
// Not a test file.
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

/// The sessions of [inboxSampleChats]: three, in three colors.
final List<SessionDto> inboxSampleSessions = [
  fakeSession(name: 'sales'),
  fakeSession(name: 'support', color: 2),
  fakeSession(serverId: 'server-2', name: 'home', color: 4),
];

/// [count] chats across [inboxSampleSessions], one a minute back from
/// [now]: every preview kind, groups, unread chats, mentions and muted
/// chats in turn, English and Arabic names. The same every run.
List<ChatRowDto> inboxSampleChats(int count, {required DateTime now}) {
  const names = [
    'Layla Hassan',
    'ليلى حسن',
    'Sam Carter',
    'Switchloft Team',
    'Noor',
    'عمر خالد',
    'Front desk',
    'Maya',
  ];
  const texts = [
    'See you at 10 tomorrow',
    'تمام، الساعة العاشرة إذن',
    'The invoice is attached',
    'Can you call me back?',
  ];
  final kinds = MessageKindDto.values;
  final top = now.millisecondsSinceEpoch ~/ 1000;
  return [
    for (var n = 0; n < count; n++)
      () {
        final session = inboxSampleSessions[n % inboxSampleSessions.length];
        final kind = kinds[n % kinds.length];
        final group = n % 5 == 3;
        return fakeChat(
          pk: count - n,
          serverId: session.serverId,
          session: session.name,
          sessionColor: session.color,
          kind: group ? ChatKindDto.group : ChatKindDto.direct,
          displayName: '${names[n % names.length]} ${n + 1}',
          lastTs: top - n * 60,
          preview: PreviewDto(
            kind: kind,
            text: kind == MessageKindDto.text || n.isEven
                ? texts[n % texts.length]
                : null,
            fromMe: n % 4 == 1,
            senderName: group ? names[(n + 2) % names.length] : null,
            revoked: n % 23 == 22,
          ),
          unread: n % 3 == 0 ? n % 7 + 1 : 0,
          unreadMentions: n % 9 == 0 ? 1 : 0,
          muted: n % 11 == 5,
        );
      }(),
  ];
}
