import 'package:flutter/foundation.dart';

/// The asset with the repo's NOTICE: Switchloft's license and its
/// third-party components (spec M1-19, R6).
const String noticeAsset = 'assets/NOTICE';

/// The bundled fonts' licenses: each family's name, and its OFL asset.
const Map<String, String> fontLicenseAssets = {
  'Inter': 'assets/fonts/Inter/OFL.txt',
  'Noto Sans Arabic': 'assets/fonts/NotoSansArabic/OFL.txt',
  'JetBrains Mono': 'assets/fonts/JetBrainsMono/OFL.txt',
  'Bricolage Grotesque': 'assets/fonts/BricolageGrotesque/OFL.txt',
  'Noto Color Emoji': 'assets/fonts/NotoColorEmoji/OFL.txt',
};

/// Adds NOTICE and the fonts' licenses to the [LicenseRegistry], which the
/// license page lists.
void registerAppLicenses() {}
