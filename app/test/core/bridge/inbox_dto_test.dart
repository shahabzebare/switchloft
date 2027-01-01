// The inbox and thread functions of the bridge, and one DTO of every kind
// they return (spec M3-08, AC5; M3-09, R11). A fake stands in for the Rust
// library: each generated function must reach its own call with its
// arguments, and what the call answers must come back whole.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/src/rust/api/inbox.dart' as rust;
import 'package:switchloft/src/rust/api/thread.dart' as rust;
import 'package:switchloft/src/rust/dto.dart';
import 'package:switchloft/src/rust/frb_generated.dart';

const _chat = ChatRef(serverId: 'server', session: 'default', chatId: '1@c.us');
const _msg = MsgRef(
  serverId: 'server',
  session: 'default',
  msgId: 'false_1@c.us_AAA',
);
// A thread's cursors name its chat (spec M3-08b, R2). Dart never reads
// them.
const _older = Cursor(value: 'm3:10:0:1:server:1@c.us:default');
const _newer = Cursor(value: 'm3:20:0:2:server:1@c.us:default');

/// A person.
PersonDto _person(String name) => PersonDto(id: '1@c.us', displayName: name);

/// One message of `kind`, with its ticks, and every field that can be
/// filled set.
MessageDto _message(int pk, MessageKindDto kind, AckDto ack) => MessageDto(
  pk: pk,
  msgId: 'false_1@c.us_M$pk',
  fromMe: pk.isEven,
  sender: _person('Sara'),
  ts: 1767139200 + pk,
  kind: kind,
  body: 'body $pk',
  mentions: [_person('Me')],
  ack: ack,
  failed: ack == AckDto.error,
  edited: pk.isOdd,
  revoked: false,
  quoted: QuotedDto(msg: _msg, senderName: 'Sara', body: 'quoted', kind: kind),
  reactions: const [ReactionDto(emoji: '👍', count: 2, mine: true)],
  media: MediaDto(
    mime: 'image/jpeg',
    filename: 'plan.jpg',
    size: 1024,
    width: 640,
    height: 480,
    durationMs: 1500,
    state: MediaStateDto.values[pk % MediaStateDto.values.length],
    path: '/cache/media/ab',
    thumbPath: '/cache/media/ab-thumb',
  ),
  location: const LocationDto(
    latitude: 51.5,
    longitude: -0.12,
    name: 'Office',
    address: 'Street 1',
    live: false,
  ),
  vcards: const ['BEGIN:VCARD\nEND:VCARD'],
  poll: const PollDto(question: 'Lunch?', options: ['Yes', 'No']),
  system: SystemDto(action: 'join', participants: [_person('Sam')]),
);

/// One message of every kind, the ticks going round.
final _page = MessagePage(
  items: [
    for (final (n, kind) in MessageKindDto.values.indexed)
      _message(n, kind, AckDto.values[n % AckDto.values.length]),
  ],
  older: _older,
  newer: _newer,
);

/// One row of every kind, the ticks going round.
final _chats = ChatPage(
  items: [
    for (final (n, kind) in ChatKindDto.values.indexed)
      ChatRowDto(
        chat: _chat,
        pk: 100 + n,
        kind: kind,
        displayName: 'Chat $n',
        avatarPath: '/cache/avatars/$n.jpg',
        sessionName: 'default',
        sessionColor: n,
        lastTs: 1767139200 - n,
        preview: PreviewDto(
          kind: MessageKindDto.values[n],
          text: 'last $n',
          fromMe: n.isEven,
          senderName: 'Sara',
          ack: AckDto.values[n],
          revoked: n == 0,
        ),
        unread: n,
        unreadMentions: n ~/ 2,
        archived: n.isOdd,
        muted: n.isEven,
        leftGroup: n == 1,
      ),
  ],
  next: const Cursor(value: 'c1:1767139196:4'),
);

/// Writes each call down, and answers with the DTOs above.
class _FakeBridge implements RustLibApi {
  final List<(Symbol, Map<Symbol, Object?>)> calls = [];

  @override
  Object? noSuchMethod(Invocation invocation) {
    calls.add((invocation.memberName, {...invocation.namedArguments}));
    return switch (invocation.memberName) {
      #crateApiInboxInbox => Future.value(_chats),
      #crateApiInboxChatRows => Future.value(_chats.items),
      #crateApiThreadMessages => Future.value(_page),
      #crateApiThreadMessagesAround => Future.value(_page),
      #crateApiThreadMessageAtOrAfter => Future<MsgRef?>.value(_msg),
      _ => Future<void>.value(),
    };
  }
}

void main() {
  late _FakeBridge bridge;

  setUp(() {
    bridge = _FakeBridge();
    RustLib.initMock(api: bridge);
  });
  tearDown(RustLib.dispose);

  test('each function reaches its own call with its arguments', () async {
    const query = InboxQuery(
      sessions: [SessionRef(serverId: 'server', name: 'default')],
      unreadOnly: true,
      groupsOnly: false,
      labelId: '7',
      archived: false,
      cursor: Cursor(value: 'c1:5:1'),
      limit: 50,
    );
    await rust.inbox(q: query);
    await rust.chatRows(q: query, chats: const [_chat]);
    await rust.messages(
      chat: _chat,
      cursor: _older,
      dir: Direction.older,
      limit: 100,
    );
    await rust.messagesAround(chat: _chat, msg: _msg, radius: 10);
    await rust.messageAtOrAfter(chat: _chat, ts: 1767139200);
    await rust.markRead(chat: _chat);

    expect(bridge.calls.map((call) => call.$1), [
      #crateApiInboxInbox,
      #crateApiInboxChatRows,
      #crateApiThreadMessages,
      #crateApiThreadMessagesAround,
      #crateApiThreadMessageAtOrAfter,
      #crateApiInboxMarkRead,
    ]);
    expect(bridge.calls.map((call) => call.$2), [
      {#q: query},
      {
        #q: query,
        #chats: const [_chat],
      },
      {#chat: _chat, #cursor: _older, #dir: Direction.older, #limit: 100},
      {#chat: _chat, #msg: _msg, #radius: 10},
      {#chat: _chat, #ts: 1767139200},
      {#chat: _chat},
    ]);
  });

  test('an inbox page has a row of every kind, whole', () async {
    final page = await rust.inbox(
      q: const InboxQuery(
        sessions: [],
        unreadOnly: false,
        groupsOnly: false,
        archived: false,
        limit: 20,
      ),
    );
    expect(page.next, const Cursor(value: 'c1:1767139196:4'));
    expect(page.items.map((row) => row.kind), ChatKindDto.values);
    final row = page.items[1];
    expect(row.chat, _chat);
    expect(row.pk, 101);
    expect(row.displayName, 'Chat 1');
    expect(row.avatarPath, '/cache/avatars/1.jpg');
    expect(row.sessionName, 'default');
    expect(row.sessionColor, 1);
    expect(row.lastTs, 1767139199);
    expect((row.unread, row.unreadMentions), (1, 0));
    expect((row.archived, row.muted), (true, false));
    expect(row.leftGroup, isTrue, reason: 'spec M3-22, R8');
    final preview = row.preview!;
    expect(preview.kind, MessageKindDto.image);
    expect(preview.text, 'last 1');
    expect((preview.fromMe, preview.revoked), (false, false));
    expect(preview.senderName, 'Sara');
    expect(preview.ack, AckDto.pending);
  });

  test('a thread page has a message of every kind, whole', () async {
    final page = await rust.messages(
      chat: _chat,
      dir: Direction.newer,
      limit: 50,
    );
    expect((page.older, page.newer), (_older, _newer));
    expect(page.items.map((message) => message.kind), MessageKindDto.values);
    expect(
      page.items.map((message) => message.ack).toSet(),
      AckDto.values.toSet(),
    );
    expect(
      page.items.map((message) => message.media!.state).toSet(),
      MediaStateDto.values.toSet(),
    );
    final message = page.items[3];
    expect(message.pk, 3);
    expect(message.msgId, 'false_1@c.us_M3');
    expect((message.fromMe, message.edited), (false, true));
    expect((message.failed, message.revoked), (false, false));
    expect(message.sender, _person('Sara'));
    expect(message.ts, 1767139203);
    expect(message.body, 'body 3');
    expect(message.mentions.single.displayName, 'Me');
    final quoted = message.quoted!;
    expect(quoted.msg, _msg);
    expect((quoted.senderName, quoted.body), ('Sara', 'quoted'));
    expect(quoted.kind, MessageKindDto.voice);
    final reaction = message.reactions.single;
    expect((reaction.emoji, reaction.count, reaction.mine), ('👍', 2, true));
    final media = message.media!;
    expect((media.mime, media.filename), ('image/jpeg', 'plan.jpg'));
    expect((media.size, media.width, media.height), (1024, 640, 480));
    expect(media.durationMs, 1500);
    expect(
      (media.path, media.thumbPath),
      ('/cache/media/ab', '/cache/media/ab-thumb'),
    );
    final location = message.location!;
    expect((location.latitude, location.longitude), (51.5, -0.12));
    expect(
      (location.name, location.address, location.live),
      ('Office', 'Street 1', false),
    );
    expect(message.vcards, ['BEGIN:VCARD\nEND:VCARD']);
    expect(message.poll!.question, 'Lunch?');
    expect(message.poll!.options, ['Yes', 'No']);
    expect(message.system!.action, 'join');
    expect(message.system!.participants.single.displayName, 'Sam');
    expect(page.items.where((message) => message.failed).length, 2);
  });

  test('a jump comes back as a message, around one or by date', () async {
    final around = await rust.messagesAround(chat: _chat, msg: _msg, radius: 5);
    expect(around.items, hasLength(MessageKindDto.values.length));
    final found = await rust.messageAtOrAfter(chat: _chat, ts: 0);
    expect(found, _msg);
    expect(
      (found!.serverId, found.session, found.msgId),
      ('server', 'default', 'false_1@c.us_AAA'),
    );
  });

  test('the two new error codes are there', () {
    expect(
      ErrorCode.values,
      containsAll([ErrorCode.notCached, ErrorCode.cancelled]),
    );
  });
}
