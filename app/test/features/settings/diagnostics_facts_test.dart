// What the diagnostics report says about the build and this computer from
// Dart's side (spec M5-05, R1).
import 'dart:ffi' show Abi;
import 'dart:io' show Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/features/settings/data/diagnostics_facts.dart';

void main() {
  test('the CPU architecture is the one in the ABI\'s name', () {
    expect(cpuArchOf(Abi.macosArm64), 'arm64');
    expect(cpuArchOf(Abi.windowsX64), 'x64');
    expect(cpuArchOf(Abi.linuxRiscv64), 'riscv64');
  });

  test('the facts of this computer name its OS and architecture', () {
    final facts = PlatformFacts.ofThisComputer();
    expect(facts.os, Platform.operatingSystem);
    expect(facts.osVersion, Platform.operatingSystemVersion);
    expect(facts.cpuArch, cpuArchOf(Abi.current()));
    expect(facts.dartVersion, isNotEmpty);
    expect(facts.flutterVersion, isNotEmpty);
  });
}
