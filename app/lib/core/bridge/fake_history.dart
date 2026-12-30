import 'dart:math';

import 'core_api.dart';

/// The account's own id in [fakeHistory]'s messages.
const String fakeHistoryMe = '15559999999@c.us';

/// How the account is named in [fakeHistory]'s messages.
const String fakeHistoryMeName = 'Me';

/// A chat's history for tests and the integration runs (spec M3-10): [count]
/// messages of [chat], oldest first, the newest at [end] and the oldest
/// about [span] before it. The same for the same arguments, on every run.
///
/// - Both directions: the other person's messages and the account's own,
///   which are delivered or read.
/// - English and Arabic text, from a few words to a few lines.
/// - Some replies, whose `quoted` names an earlier message of the chat.
/// - Bursts of messages on some days and none on others: the gaps between
///   messages are minutes, hours or days, scaled to fill [span], so the
///   date separators show up.
///
/// The row ids run from [firstPk] up, in the chat's order.
List<MessageDto> fakeHistory(
  ChatRef chat, {
  required int count,
  required DateTime end,
  Duration span = const Duration(days: 730),
  int firstPk = 1,
  int seed = 1,
  String contactName = '+15550000001',
}) {
  if (count <= 0) return const [];
  final random = Random(seed);
  // The gap before each message but the first, in made-up units: mostly
  // minutes, sometimes hours, now and then days.
  final gaps = [
    for (var i = 1; i < count; i++)
      switch (random.nextInt(100)) {
        < 70 => 1 + random.nextInt(10),
        < 95 => 60 + random.nextInt(300),
        _ => 1440 + random.nextInt(4320),
      },
  ];
  final total = gaps.fold<int>(0, (sum, gap) => sum + gap);
  final scale = total == 0 ? 0.0 : span.inSeconds / total;
  final endTs = end.millisecondsSinceEpoch ~/ 1000;
  final times = List<int>.filled(count, endTs);
  for (var i = count - 2; i >= 0; i--) {
    times[i] = times[i + 1] - (gaps[i] * scale).round();
  }

  final messages = <MessageDto>[];
  for (var i = 0; i < count; i++) {
    final fromMe = random.nextInt(100) < 45;
    final arabic = random.nextInt(100) < 40;
    final words = arabic ? _arabic : _english;
    final parts = 1 + random.nextInt(random.nextInt(10) < 8 ? 2 : 6);
    final body = [
      for (var p = 0; p < parts; p++) words[random.nextInt(words.length)],
    ].join(arabic ? '، ' : ', ');
    QuotedDto? quoted;
    if (i > 3 && random.nextInt(100) < 8) {
      final target = messages[i - 1 - random.nextInt(min(i, 40))];
      quoted = QuotedDto(
        msg: MsgRef(
          serverId: chat.serverId,
          session: chat.session,
          msgId: target.msgId,
        ),
        senderName: target.sender?.displayName,
        body: target.body,
        kind: MessageKindDto.text,
      );
    }
    final pk = firstPk + i;
    messages.add(
      MessageDto(
        pk: pk,
        msgId: '${fromMe}_${chat.chatId}_H${pk.toString().padLeft(6, '0')}',
        fromMe: fromMe,
        sender: fromMe
            ? const PersonDto(id: fakeHistoryMe, displayName: fakeHistoryMeName)
            : PersonDto(id: chat.chatId, displayName: contactName),
        ts: times[i],
        kind: MessageKindDto.text,
        body: body,
        mentions: const [],
        ack: fromMe ? (random.nextBool() ? AckDto.read : AckDto.device) : null,
        failed: false,
        edited: false,
        revoked: false,
        quoted: quoted,
        reactions: const [],
      ),
    );
  }
  return messages;
}

const _english = [
  'See you at ten',
  'On my way',
  'Can you send me the file?',
  'Thanks!',
  'The meeting moved to Thursday afternoon, after lunch',
  'I left the keys at the front desk',
  'Sounds good to me',
  'Did you see the new plan? I think the second option works better for '
      'everyone, but let me know what you think before Friday',
  'Call me when you are free',
  'Happy birthday 🎉',
];

const _arabic = [
  'صباح الخير',
  'في الطريق',
  'هل يمكنك إرسال الملف؟',
  'شكرًا جزيلًا',
  'تأجل الاجتماع إلى يوم الخميس بعد الظهر',
  'تركت المفاتيح عند الاستقبال',
  'فكرة ممتازة',
  'هل رأيت الخطة الجديدة؟ أظن أن الخيار الثاني أفضل للجميع، أخبرني برأيك '
      'قبل يوم الجمعة',
  'اتصل بي عندما تكون متفرغًا',
  'كل عام وأنت بخير',
];
