import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';

/// How many of a LID's last digits stand for a member nobody knows more
/// about (research contacts §8.1, "short LID").
const int _shortLidDigits = 4;

/// The name a group's member shows under (spec M3-22, R6): their saved
/// name, else `~` and the name they gave themselves, else their phone
/// number, else the last digits of their LID.
String memberDisplayName(ParticipantDto member, AppLocalizations l10n) {
  final name = member.name?.trim();
  if (name != null && name.isNotEmpty) return name;
  final pushname = member.pushname?.trim();
  if (pushname != null && pushname.isNotEmpty) {
    return l10n.groupMemberPushname(pushname);
  }
  final phone = memberPhone(member);
  if (phone != null) return phone;
  final digits = _digits(member.id);
  final short = digits.length > _shortLidDigits
      ? digits.substring(digits.length - _shortLidDigits)
      : digits;
  return l10n.groupMemberShortLid(short);
}

/// A member's phone number, `+` and its digits, from their phone id; null
/// when it isn't known.
String? memberPhone(ParticipantDto member) {
  final pn = member.pn;
  if (pn == null) return null;
  final digits = _digits(pn);
  return digits.isEmpty ? null : '+$digits';
}

/// The digits of an id's user part.
String _digits(String id) => id.split('@').first.replaceAll(RegExp(r'\D'), '');
