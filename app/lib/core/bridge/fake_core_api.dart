import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'core_api.dart';

/// A [CoreApi] for tests (spec M1-16, R8). It returns what the test puts in,
/// and [push] sends events as the core would.
///
/// The real app never uses it, so a release build leaves it out.
class FakeCoreApi implements CoreApi {
  /// A core with these servers, sessions, settings (JSON text by key) and
  /// chats.
  FakeCoreApi({
    List<ServerDto> servers = const [],
    List<SessionDto> sessions = const [],
    Map<String, String> settings = const {},
    List<ChatRowDto> chats = const [],
    Map<ChatRef, Set<String>> chatLabels = const {},
    Map<ChatRef, List<MessageDto>> history = const {},
    List<SearchHitDto> searchHits = const [],
    this.caps = const CapsDto(capabilities: []),
    this.appInfo = const AppInfo(
      appVersion: '0.0.0',
      coreVersion: '0.0.0',
      schemaVersion: 1,
    ),
  }) : servers = [...servers],
       sessions = [...sessions],
       settings = {...settings},
       chats = [...chats],
       chatLabels = {...chatLabels},
       history = {
         for (final MapEntry(:key, :value) in history.entries) key: [...value],
       },
       searchHits = [...searchHits];

  /// What [listServers] returns. The calls that change servers change it.
  final List<ServerDto> servers;

  /// What [listSessions] returns.
  final List<SessionDto> sessions;

  /// What [getSettings] returns and [setSetting] changes, as JSON text.
  final Map<String, String> settings;

  /// What [capabilities] returns.
  CapsDto caps;

  /// What [inbox] and [chatRows] list, in any order: they filter and sort
  /// it as the core does (spec M3-08, R2). A test changes it, then pushes
  /// the events that say so.
  final List<ChatRowDto> chats;

  /// The label ids of each chat, for [InboxQuery.labelId].
  final Map<ChatRef, Set<String>> chatLabels;

  /// Each chat's stored messages, oldest first: what [messages],
  /// [messagesAround], [messageAtOrAfter] and [messageRows] read, with the
  /// core's paging rules (spec M3-08). The whole history is stored, so an
  /// older page never comes back empty short of the start. A test changes
  /// it, then pushes the [UiEvent_MessagesChanged] that says so.
  final Map<ChatRef, List<MessageDto>> history;

  /// What [search] finds, in any order: a hit matches when its snippet has
  /// each word of the query's text (case-insensitive) and it passes the
  /// query's filters, the sender by its name. They come newest first, a
  /// page at a time, with the count on the first page, as the core does
  /// (spec M3-21).
  final List<SearchHitDto> searchHits;

  /// Every [search] call, in order.
  final List<SearchQueryDto> searchCalls = [];

  /// What [search] waits for before it answers, while it is set.
  Completer<void>? holdSearch;

  /// Every [messages] call, in order.
  final List<({ChatRef chat, Cursor? cursor, Direction dir, int limit})>
  messagesCalls = [];

  /// Every [messagesAround] call, in order.
  final List<({ChatRef chat, MsgRef msg, int radius})> messagesAroundCalls = [];

  /// Every [messageAtOrAfter] call, in order.
  final List<({ChatRef chat, int ts})> messageAtOrAfterCalls = [];

  /// Every [messageRows] call, in order.
  final List<({ChatRef chat, List<int> pks})> messageRowsCalls = [];

  /// What [messages] waits for before it answers, while it is set: a test
  /// holds a page with it. The page is read when it is asked for.
  Completer<void>? holdMessages;

  /// How long the thread calls ([messages], [messagesAround],
  /// [messageAtOrAfter] and [messageRows]) wait before they answer, when
  /// set. The real core answers through the bridge in a later event, never
  /// in the microtasks of the frame that asked; integration runs set this
  /// so a page never lands between a scroll step and that frame's layout.
  Duration? answerDelay;

  /// Waits [answerDelay], when it is set.
  Future<void> _later() async {
    final delay = answerDelay;
    if (delay != null) await Future<void>.delayed(delay);
  }

  /// What [messageAtOrAfter] waits for before it answers, while it is set.
  Completer<void>? holdMessageAtOrAfter;

  /// What the next [messageRows] call waits for before it answers, when it
  /// is set. That call takes it. Its rows are read when they are asked for.
  Completer<void>? holdMessageRows;

  /// Every query [inbox] got, in order.
  final List<InboxQuery> inboxQueries = [];

  /// Every [chatRows] call, in order.
  final List<({InboxQuery query, List<ChatRef> chats})> chatRowsCalls = [];

  /// What [inbox] waits for before it answers, while it is set: a test
  /// holds a page with it. The page is read when it is asked for.
  Completer<void>? holdInbox;

  /// What the next [chatRows] call waits for before it answers, when it is
  /// set. That call takes it, so the calls after it answer at once. Its
  /// rows are read when it is asked for.
  Completer<void>? holdChatRows;

  /// What [init] returns.
  final AppInfo appInfo;

  /// What the next call throws, once.
  BridgeError? nextError;

  /// Every [ensureAvatars] call, in order.
  final List<List<ChatRef>> ensureAvatarsCalls = [];

  /// Every [refreshAvatar] call, in order.
  final List<ChatRef> refreshAvatarCalls = [];

  /// What [storageUsage] returns. A lower `storage.media_cache_max_bytes`
  /// through [setSetting] evicts in it as the core does: the cache's bytes
  /// and files drop to fit the limit. [clearMediaCache] empties it, but for
  /// the [skippedFiles].
  StorageUsageDto storage = const StorageUsageDto(
    mediaBytes: 0,
    mediaFiles: 0,
    dbBytes: 0,
    capBytes: 2 * 1024 * 1024 * 1024,
  );

  /// How many skipped files [clearMediaCache] says there were, each of
  /// [skippedFileBytes].
  int skippedFiles = 0;

  /// The size of each skipped file.
  int skippedFileBytes = 0;

  /// How many times [storageUsage] was called.
  int storageUsageCalls = 0;

  /// How many times [clearMediaCache] was called.
  int clearMediaCacheCalls = 0;

  /// What [clearMediaCache] waits for before it answers, while it is set.
  Completer<void>? holdClear;

  /// What [setWindowState] was told, in order.
  final List<({bool visible, ChatRef? focusedChat})> windowStates = [];

  /// Replaces what [addServer] does, for example to push its steps first.
  Future<ServerDto> Function(AddServerInput input)? onAddServer;

  /// The stream of the last [uiEvents] call. It keeps what is pushed until
  /// somebody listens, and from then on delivers it at once: one `pump` after
  /// a [push] shows what it did.
  StreamController<UiEventBatch> _events = StreamController(sync: true);
  bool _isTaken = false;

  /// Sends a batch to whoever listens. Before anybody does, it waits.
  void push(List<UiEvent> events) => _events.add(UiEventBatch(events: events));

  void _failOnce() {
    final error = nextError;
    nextError = null;
    if (error != null) throw error;
  }

  @override
  Future<AppInfo> init(InitConfig config) async {
    _failOnce();
    return appInfo;
  }

  @override
  Stream<UiEventBatch> uiEvents() {
    if (_isTaken) {
      unawaited(_events.close());
      _events = StreamController(sync: true);
    }
    _isTaken = true;
    return _events.stream;
  }

  @override
  Future<void> setWindowState({
    required bool visible,
    ChatRef? focusedChat,
  }) async {
    _failOnce();
    windowStates.add((visible: visible, focusedChat: focusedChat));
  }

  @override
  Future<ServerDto> addServer(AddServerInput input) async {
    _failOnce();
    final onAddServer = this.onAddServer;
    if (onAddServer != null) return onAddServer(input);
    final added = fakeServer(
      id: 'added-${++_added}',
      name: input.name ?? Uri.parse(input.baseUrl).host,
      baseUrl: input.baseUrl,
      sessionCount: 0,
    );
    servers.add(added);
    return added;
  }

  int _added = 0;

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) async {
    _failOnce();
    final index = servers.indexWhere((server) => server.id == id);
    if (index < 0) {
      throw const BridgeError(
        code: ErrorCode.notFound,
        message: 'no such server',
      );
    }
    final old = servers[index];
    return servers[index] = ServerDto(
      id: old.id,
      name: patch.name ?? old.name,
      baseUrl: patch.baseUrl ?? old.baseUrl,
      engine: old.engine,
      version: old.version,
      tier: old.tier,
      workerId: old.workerId,
      keyScope: old.keyScope,
      connection: old.connection,
      insecureHttp: old.insecureHttp,
      sessionCount: old.sessionCount,
      lastSeenAt: old.lastSeenAt,
    );
  }

  @override
  Future<void> removeServer(String id) async {
    _failOnce();
    servers.removeWhere((server) => server.id == id);
    sessions.removeWhere((session) => session.serverId == id);
  }

  @override
  Future<List<ServerDto>> listServers() async {
    _failOnce();
    return [...servers];
  }

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) async {
    _failOnce();
    return [
      for (final session in sessions)
        if (serverId == null || session.serverId == serverId) session,
    ];
  }

  @override
  Future<CapsDto> capabilities(SessionRef session) async {
    _failOnce();
    return caps;
  }

  @override
  Future<ChatPage> inbox(InboxQuery query) async {
    _failOnce();
    inboxQueries.add(query);
    final listed = _listed(query);
    final after = _place(query.cursor);
    final below = after == null
        ? listed
        : listed.where((row) => _isAbove(after, row)).toList();
    final limit = query.limit.clamp(1, 200);
    final items = below.take(limit).toList();
    final page = ChatPage(
      items: items,
      next: below.length > limit ? _cursor(items.last) : null,
    );
    final hold = holdInbox;
    if (hold != null) await hold.future;
    return page;
  }

  @override
  Future<List<ChatRowDto>> chatRows(
    InboxQuery query,
    List<ChatRef> chats,
  ) async {
    _failOnce();
    chatRowsCalls.add((query: query, chats: [...chats]));
    if (chats.length > 200) {
      throw const BridgeError(
        code: ErrorCode.invalidInput,
        message: 'at most 200 chats at a time',
      );
    }
    final asked = chats.toSet();
    final rows = [
      for (final row in _listed(query))
        if (asked.contains(row.chat)) row,
    ];
    final hold = holdChatRows;
    holdChatRows = null;
    if (hold != null) await hold.future;
    return rows;
  }

  /// What [query] lists of [chats], as the core orders it, without its
  /// cursor and limit.
  List<ChatRowDto> _listed(InboxQuery query) {
    final sessions = query.sessions.toSet();
    final listed = [
      for (final row in chats)
        if (row.kind != ChatKindDto.status &&
            row.kind != ChatKindDto.channel &&
            row.archived == query.archived &&
            (!query.unreadOnly || row.unread > 0) &&
            (!query.groupsOnly || row.kind == ChatKindDto.group) &&
            (query.labelId == null ||
                (chatLabels[row.chat]?.contains(query.labelId) ?? false)) &&
            (sessions.isEmpty ||
                sessions.contains(
                  SessionRef(
                    serverId: row.chat.serverId,
                    name: row.chat.session,
                  ),
                )))
          row,
    ];
    final seen = <ChatRef>{};
    return listed.where((row) => seen.add(row.chat)).toList()
      ..sort((a, b) => _isAbove(a.lastTsPk, b) ? -1 : 1);
  }

  /// The fake's own cursor: where a row sorts.
  static Cursor _cursor(ChatRowDto row) =>
      Cursor(value: 'fake:${row.lastTs}:${row.pk}');

  /// Where [cursor] sorts, if it is one of this fake's.
  static (int, int)? _place(Cursor? cursor) {
    final parts = cursor?.value.split(':');
    if (parts == null || parts.length != 3 || parts[0] != 'fake') {
      return null;
    }
    return (int.parse(parts[1]), int.parse(parts[2]));
  }

  /// Whether [place] sorts above [row]: newer, or as new with a higher pk.
  static bool _isAbove((int, int) place, ChatRowDto row) =>
      place.$1 > row.lastTs || (place.$1 == row.lastTs && place.$2 > row.pk);

  @override
  Future<MessagePage> messages(
    ChatRef chat, {
    Cursor? cursor,
    required Direction dir,
    required int limit,
  }) async {
    _failOnce();
    messagesCalls.add((chat: chat, cursor: cursor, dir: dir, limit: limit));
    final all = history[chat] ?? const [];
    final count = limit.clamp(1, 500);
    final from = _messagePlace(chat, cursor);
    final List<MessageDto> items;
    switch (dir) {
      case Direction.older:
        // Before the cursor's message, or from the newest without one.
        final before = cursor == null ? all.length : (from ?? 0);
        items = all.sublist((before - count).clamp(0, before), before);
      case Direction.newer:
        final after = cursor == null ? 0 : (from ?? all.length - 1) + 1;
        items = all.sublist(after, (after + count).clamp(after, all.length));
    }
    final page = _page(chat, items, bound: cursor);
    final hold = holdMessages;
    if (hold != null) await hold.future;
    await _later();
    return page;
  }

  @override
  Future<MessagePage> messagesAround(
    ChatRef chat,
    MsgRef msg, {
    required int radius,
  }) async {
    _failOnce();
    messagesAroundCalls.add((chat: chat, msg: msg, radius: radius));
    final all = history[chat] ?? const [];
    final at = all.indexWhere((m) => m.msgId == msg.msgId);
    if (at < 0) {
      throw const BridgeError(
        code: ErrorCode.notCached,
        message: "the message isn't cached",
      );
    }
    final side = radius.clamp(0, 250);
    final page = _page(
      chat,
      all.sublist(
        (at - side).clamp(0, at),
        (at + side + 1).clamp(at + 1, all.length),
      ),
    );
    await _later();
    return page;
  }

  @override
  Future<MsgRef?> messageAtOrAfter(ChatRef chat, int ts) async {
    _failOnce();
    messageAtOrAfterCalls.add((chat: chat, ts: ts));
    final found = (history[chat] ?? const <MessageDto>[])
        .where((m) => m.ts >= ts)
        .firstOrNull;
    final hold = holdMessageAtOrAfter;
    if (hold != null) await hold.future;
    await _later();
    return found == null
        ? null
        : MsgRef(
            serverId: chat.serverId,
            session: chat.session,
            msgId: found.msgId,
          );
  }

  @override
  Future<List<MessageDto>> messageRows(ChatRef chat, List<int> pks) async {
    _failOnce();
    messageRowsCalls.add((chat: chat, pks: [...pks]));
    if (pks.length > 200) {
      throw const BridgeError(
        code: ErrorCode.invalidInput,
        message: 'at most 200 messages at a time',
      );
    }
    final asked = pks.toSet();
    final rows = [
      for (final m in history[chat] ?? const <MessageDto>[])
        if (asked.contains(m.pk)) m,
    ];
    final hold = holdMessageRows;
    holdMessageRows = null;
    if (hold != null) await hold.future;
    await _later();
    return rows;
  }

  /// The page of [items], a run of [chat]'s history, with the core's
  /// cursors: older from its first message unless that is the oldest, and
  /// newer from its last unless that is the newest. An empty page's are
  /// [bound]'s, where there is something that way.
  MessagePage _page(ChatRef chat, List<MessageDto> items, {Cursor? bound}) {
    final all = history[chat] ?? const [];
    if (items.isEmpty) {
      final at = _messagePlace(chat, bound);
      return MessagePage(
        items: const [],
        older: at != null && at > 0 ? bound : null,
        newer: at != null && at < all.length - 1 ? bound : null,
      );
    }
    final first = all.indexOf(items.first);
    final last = all.indexOf(items.last);
    return MessagePage(
      items: [...items],
      older: first > 0 ? _messageCursor(items.first) : null,
      newer: last < all.length - 1 ? _messageCursor(items.last) : null,
    );
  }

  /// The fake's own thread cursor: the message's row id, as text the
  /// thread treats as opaque.
  static Cursor _messageCursor(MessageDto message) =>
      Cursor(value: 'fake-m:${message.pk}');

  /// Where [cursor]'s message is in [chat]'s history, if it is one of this
  /// fake's and the message is still there.
  int? _messagePlace(ChatRef chat, Cursor? cursor) {
    final parts = cursor?.value.split(':');
    if (parts == null || parts.length != 2 || parts[0] != 'fake-m') {
      return null;
    }
    final pk = int.tryParse(parts[1]);
    final at = (history[chat] ?? const []).indexWhere((m) => m.pk == pk);
    return at < 0 ? null : at;
  }

  @override
  Future<SearchPageDto> search(SearchQueryDto query) async {
    _failOnce();
    searchCalls.add(query);
    final words = query.text
        .toLowerCase()
        .split(RegExp(r'\s+'))
        .where((word) => word.isNotEmpty)
        .toList();
    final sessions = query.sessions.toSet();
    final sender = query.sender?.toLowerCase();
    final found = [
      for (final hit in searchHits)
        if (words.isNotEmpty &&
            words.every(hit.snippet.text.toLowerCase().contains) &&
            (sessions.isEmpty ||
                sessions.contains(
                  SessionRef(
                    serverId: hit.chat.serverId,
                    name: hit.chat.session,
                  ),
                )) &&
            (query.chat == null || query.chat == hit.chat) &&
            (sender == null ||
                (hit.senderName ?? '').toLowerCase().contains(sender)) &&
            (query.fromTs == null || hit.ts >= query.fromTs!) &&
            (query.toTs == null || hit.ts <= query.toTs!))
          hit,
    ]..sort((a, b) => b.ts.compareTo(a.ts));
    final from = switch (query.cursor?.value.split(':')) {
      ['fake-s', final at] => int.parse(at),
      _ => 0,
    };
    final limit = query.limit.clamp(1, 500);
    final items = found.skip(from).take(limit).toList();
    final page = SearchPageDto(
      items: items,
      next: from + limit < found.length
          ? Cursor(value: 'fake-s:${from + limit}')
          : null,
      total: query.cursor == null ? math.min(found.length, 1000) : null,
    );
    final hold = holdSearch;
    if (hold != null) await hold.future;
    return page;
  }

  @override
  Future<List<SettingDto>> getSettings() async {
    _failOnce();
    return [
      for (final MapEntry(:key, :value) in settings.entries)
        SettingDto(name: key, valueJson: value),
    ];
  }

  @override
  Future<void> setSetting(String key, String valueJson) async {
    _failOnce();
    settings[key] = valueJson;
    if (key == 'storage.media_cache_max_bytes') {
      final limit = jsonDecode(valueJson);
      if (limit is int) _evictTo(limit);
    }
  }

  /// Keeps the cache within [limit], as the core's eviction does: whole
  /// files go, each of the average size.
  void _evictTo(int limit) {
    var StorageUsageDto(:mediaBytes, :mediaFiles) = storage;
    final each = mediaFiles == 0 ? 0 : mediaBytes ~/ mediaFiles;
    while (mediaBytes > limit && mediaFiles > 0) {
      mediaBytes -= each;
      mediaFiles -= 1;
    }
    storage = StorageUsageDto(
      mediaBytes: mediaFiles == 0 ? 0 : mediaBytes,
      mediaFiles: mediaFiles,
      dbBytes: storage.dbBytes,
      capBytes: limit,
    );
  }

  @override
  Future<void> ensureAvatars(List<ChatRef> chats) async {
    _failOnce();
    ensureAvatarsCalls.add(List.unmodifiable(chats));
  }

  @override
  Future<void> refreshAvatar(ChatRef chat) async {
    _failOnce();
    refreshAvatarCalls.add(chat);
  }

  @override
  Future<StorageUsageDto> storageUsage() async {
    storageUsageCalls += 1;
    _failOnce();
    return storage;
  }

  @override
  Future<ClearResultDto> clearMediaCache() async {
    clearMediaCacheCalls += 1;
    await holdClear?.future;
    _failOnce();
    final kept = skippedFiles * skippedFileBytes;
    final freed = storage.mediaBytes - kept;
    storage = StorageUsageDto(
      mediaBytes: kept,
      mediaFiles: skippedFiles,
      dbBytes: storage.dbBytes,
      capBytes: storage.capBytes,
    );
    return ClearResultDto(freedBytes: freed, skippedFiles: skippedFiles);
  }
}

extension on ChatRowDto {
  /// Where it sorts in the inbox.
  (int, int) get lastTsPk => (lastTs, pk);
}

/// The event that says these messages of [chat] changed, as the core sends
/// it: [pks] empty means "too many to tell".
UiEvent fakeMessagesChanged(ChatRef chat, List<int> pks) =>
    UiEvent.messagesChanged(chat: chat, pks: Int64List.fromList(pks));

/// A server for a test: connected, with one session.
ServerDto fakeServer({
  String id = 'server-1',
  String name = 'Office',
  String baseUrl = 'https://waha.example.com',
  EngineDto engine = EngineDto.gows,
  String? version = '2026.10.1',
  ConnectionDto connection = const ConnectionDto.connected(),
  bool insecureHttp = false,
  int sessionCount = 1,
}) => ServerDto(
  id: id,
  name: name,
  baseUrl: baseUrl,
  engine: engine,
  version: version,
  tier: TierDto.core,
  keyScope: const KeyScopeDto.admin(),
  connection: connection,
  insecureHttp: insecureHttp,
  sessionCount: sessionCount,
);

/// A chat row for a test: a direct chat of `server-1`'s `default` session,
/// with a text from the other person as its preview.
ChatRowDto fakeChat({
  required int pk,
  String? chatId,
  String serverId = 'server-1',
  String session = 'default',
  ChatKindDto kind = ChatKindDto.direct,
  String? displayName,
  String? avatarPath,
  int? sessionColor = 0,
  int lastTs = 1767139200,
  PreviewDto? preview = const PreviewDto(
    kind: MessageKindDto.text,
    text: 'Hello',
    fromMe: false,
    revoked: false,
  ),
  int unread = 0,
  int unreadMentions = 0,
  bool archived = false,
  bool muted = false,
}) => ChatRowDto(
  chat: ChatRef(
    serverId: serverId,
    session: session,
    chatId:
        chatId ??
        (kind == ChatKindDto.group
            ? '1203630000${pk.toString().padLeft(8, '0')}@g.us'
            : '1555${pk.toString().padLeft(7, '0')}@c.us'),
  ),
  pk: pk,
  kind: kind,
  displayName: displayName ?? 'Chat $pk',
  avatarPath: avatarPath,
  sessionName: session,
  sessionColor: sessionColor,
  lastTs: lastTs,
  preview: preview,
  unread: unread,
  unreadMentions: unreadMentions,
  archived: archived,
  muted: muted,
);

/// A session for a test: it works, and has nothing unread.
SessionDto fakeSession({
  String serverId = 'server-1',
  String name = 'default',
  SessionStatusDto status = const SessionStatusDto.working(),
  StatusDataDto statusData = const StatusDataDto.none(),
  int? color = 0,
}) => SessionDto(
  serverId: serverId,
  name: name,
  status: status,
  statusData: statusData,
  color: color,
  unreadChats: 0,
  unreadMessages: 0,
  unreadMentions: 0,
);

/// A text message for a test, of `server-1`'s `default` session's chat
/// [chatId]: from the other person unless [fromMe], sent at [ts], delivered
/// when it is the account's own.
MessageDto fakeMessage({
  required int pk,
  String body = 'Hello',
  bool fromMe = false,
  int ts = 1767139200,
  String chatId = '15550000001@c.us',
  String senderName = '+15550000001',
  AckDto? ack,
  QuotedDto? quoted,
  MessageKindDto kind = MessageKindDto.text,
}) => MessageDto(
  pk: pk,
  msgId: '${fromMe}_${chatId}_M$pk',
  fromMe: fromMe,
  sender: PersonDto(
    id: fromMe ? '15559999999@c.us' : chatId,
    displayName: fromMe ? 'Me' : senderName,
  ),
  ts: ts,
  kind: kind,
  body: body,
  mentions: const [],
  ack: ack ?? (fromMe ? AckDto.device : null),
  failed: false,
  edited: false,
  revoked: false,
  quoted: quoted,
  reactions: const [],
);

/// A search hit for a test (spec M3-21): a message of `server-1`'s
/// `default` session's chat [chatId], with [text] as its snippet and the
/// first match of [highlight] in it highlighted.
SearchHitDto fakeSearchHit({
  required int pk,
  required int ts,
  String text = 'Hello there',
  String? highlight,
  String chatId = '15550000001@c.us',
  String chatName = 'Chat',
  String serverId = 'server-1',
  String session = 'default',
  int? sessionColor = 0,
  String? senderName = '+15550000001',
}) {
  final at = highlight == null ? -1 : text.indexOf(highlight);
  return SearchHitDto(
    msg: MsgRef(
      serverId: serverId,
      session: session,
      msgId: 'false_${chatId}_M$pk',
    ),
    chat: ChatRef(serverId: serverId, session: session, chatId: chatId),
    chatName: chatName,
    sessionName: session,
    sessionColor: sessionColor,
    senderName: senderName,
    ts: ts,
    snippet: SnippetDto(
      text: text,
      highlights: [
        if (at >= 0) HighlightDto(start: at, end: at + highlight!.length),
      ],
    ),
  );
}
