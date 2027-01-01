// Mentions in a bubble (spec M3-11, R3). The core names the people a
// message mentions (MessageDto.mentions, plan §5.4); Dart only matches the
// text's `@<digits>` tokens to them.
import '../../../core/bridge/core_api.dart';
import '../../../core/text/format_spans.dart';

/// Names the people [mentions] lists, by the digits of their id: the user
/// part of a person's `@c.us` or `@lid` id. Groups, channels and broadcasts
/// are never mentions. A number none of them has names no one.
MentionNamer mentionNamer(List<PersonDto> mentions) {
  if (mentions.isEmpty) return _nobody;
  final names = <String, String>{};
  for (final person in mentions) {
    final number = _number(person.id);
    if (number != null) names.putIfAbsent(number, () => person.displayName);
  }
  return (number) => names[number];
}

String? _nobody(String number) => null;

/// The digits of a person's id, without a device (`:N`), or null for an id
/// that isn't a person's.
String? _number(String id) {
  final at = id.lastIndexOf('@');
  if (at <= 0) return null;
  final server = id.substring(at + 1);
  if (server != 'c.us' && server != 'lid' && server != 's.whatsapp.net') {
    return null;
  }
  var user = id.substring(0, at);
  final device = user.indexOf(':');
  if (device >= 0) user = user.substring(0, device);
  return _digits.hasMatch(user) ? user : null;
}

final _digits = RegExp(r'^[0-9]+$');
