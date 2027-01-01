// A group member's display name (spec M3-22, R6): saved name, then
// ~pushname, then the formatted phone, then a short LID.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/features/groups/ui/member_name.dart';

final _en = lookupAppLocalizations(const Locale('en'));

void main() {
  test('the saved name, then ~pushname, then the phone, then a short LID', () {
    final everything = fakeMember(
      id: '100000000000022@lid',
      pn: '22222222222@c.us',
      name: 'Alex Rivera',
      pushname: 'Alex',
    );
    expect(memberDisplayName(everything, _en), 'Alex Rivera');
    final pushname = fakeMember(
      id: '100000000000022@lid',
      pn: '22222222222@c.us',
      name: '  ',
      pushname: 'Alex',
    );
    expect(memberDisplayName(pushname, _en), '~Alex');
    final phone = fakeMember(id: '100000000000022@lid', pn: '22222222222@c.us');
    expect(memberDisplayName(phone, _en), '+22222222222');
    final lid = fakeMember(id: '100000000004521@lid');
    expect(memberDisplayName(lid, _en), '…4521');
    final contact = fakeMember(id: '15550001111@c.us', pn: '15550001111@c.us');
    expect(memberDisplayName(contact, _en), '+15550001111');
  });

  test('the phone is + and the digits of the phone id, or nothing', () {
    expect(
      memberPhone(fakeMember(id: '1@lid', pn: '4477001@c.us')),
      '+4477001',
    );
    expect(memberPhone(fakeMember(id: '1@lid')), isNull);
  });
}
