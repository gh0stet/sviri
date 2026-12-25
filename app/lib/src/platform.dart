import 'dart:io' as io;

import 'package:flutter/services.dart';

/// Calls answered by `MainActivity.kt` on Android.
abstract final class Platform {
  static const channel = MethodChannel('music_app/platform');

  static bool get isDesktop => io.Platform.isWindows || io.Platform.isLinux || io.Platform.isMacOS;

  /// Private folder that the system does not clear on its own.
  static Future<String> dataDir() async {
    if (!isDesktop) return (await channel.invokeMethod<String>('dataDir'))!;
    final env = io.Platform.environment;
    // On Windows not the roaming folder, which some networks copy at every sign-in.
    final parent = switch (io.Platform.operatingSystem) {
      'windows' => env['LOCALAPPDATA'],
      'macos' => '${env['HOME']}/Library/Application Support',
      _ => env['XDG_DATA_HOME'] ?? '${env['HOME']}/.local/share',
    };
    return '$parent${io.Platform.pathSeparator}Music App';
  }

  /// Asks for access to audio files. Returns false if the user refused. Android only.
  static Future<bool> requestAudioPermission() async =>
      (await channel.invokeMethod<bool>('requestAudioPermission'))!;

  /// Opens what the user has allowed this app, in the settings of the system. Android only.
  static Future<void> openAppSettings() => channel.invokeMethod('openAppSettings');

  /// Where Bluetooth speakers and headphones are connected. Android only.
  static Future<void> openBluetooth() => channel.invokeMethod('openBluetooth');

  /// Every song in the system media index. Android only.
  static Future<List<String>> audioFiles() async =>
      (await channel.invokeListMethod<String>('audioFiles'))!;

  /// Asks if the songs at [paths] may be changed. Returns false if the user refused. Android only.
  static Future<bool> requestWriteAccess(List<String> paths) async =>
      (await channel.invokeMethod<bool>('requestWriteAccess', paths))!;

  /// Opens a song to change it and returns its file descriptor, which is good until the next song
  /// is opened. The player lets go of the song until [closeSong]. Android only.
  static Future<int> openSong(String path) async =>
      (await channel.invokeMethod<int>('openSong', path))!;

  /// Call this after the last song. Android only.
  static Future<void> closeSong() => channel.invokeMethod('closeSong');

  /// What the user calls this phone. Android only.
  static Future<String> deviceName() async => (await channel.invokeMethod<String>('deviceName'))!;

  /// Opens the camera and returns the pairing code it sees, or null if the user went back.
  /// Android only.
  static Future<String?> scanCode() => channel.invokeMethod<String>('scanCode');

  /// A code that was scanned while Android restarted the UI behind the camera. Android only.
  static Future<String?> missedCode() => channel.invokeMethod<String>('missedCode');

  /// Lets downloads go on while the app is closed or the screen is off. Android only.
  static Future<void> keepDownloading() => channel.invokeMethod('keepDownloading');
}
