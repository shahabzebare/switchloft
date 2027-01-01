import 'dart:ffi' show Abi;
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show immutable;
import 'package:flutter/services.dart' show FlutterVersion;
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'diagnostics_facts.g.dart';

/// What the diagnostics report says about the build and this computer that
/// only Dart knows (spec M5-05, R1). Nothing in it is personal: the OS's
/// version is its name, release and build, never the computer's name.
@immutable
final class PlatformFacts {
  /// These facts.
  const PlatformFacts({
    required this.flutterVersion,
    required this.dartVersion,
    required this.os,
    required this.osVersion,
    required this.cpuArch,
  });

  /// The facts of this build on this computer.
  factory PlatformFacts.ofThisComputer() => PlatformFacts(
    flutterVersion: FlutterVersion.version ?? 'unknown',
    dartVersion:
        FlutterVersion.dartVersion ?? Platform.version.split(' ').first,
    os: Platform.operatingSystem,
    osVersion: Platform.operatingSystemVersion,
    cpuArch: cpuArchOf(Abi.current()),
  );

  /// Flutter's version, for example `3.50.1`.
  final String flutterVersion;

  /// Dart's version, for example `3.14.0`.
  final String dartVersion;

  /// The OS: `macos`, `windows` or `linux`.
  final String os;

  /// The OS's version, as the OS gives it.
  final String osVersion;

  /// The CPU architecture, for example `arm64` or `x64`.
  final String cpuArch;

  @override
  bool operator ==(Object other) =>
      other is PlatformFacts &&
      other.flutterVersion == flutterVersion &&
      other.dartVersion == dartVersion &&
      other.os == os &&
      other.osVersion == osVersion &&
      other.cpuArch == cpuArch;

  @override
  int get hashCode =>
      Object.hash(flutterVersion, dartVersion, os, osVersion, cpuArch);
}

/// The architecture in [abi]'s name: `arm64` of `macos_arm64`.
String cpuArchOf(Abi abi) => abi.toString().split('_').skip(1).join('_');

/// The facts of this build on this computer. Tests replace them.
@Riverpod(keepAlive: true)
PlatformFacts platformFacts(Ref ref) => PlatformFacts.ofThisComputer();
