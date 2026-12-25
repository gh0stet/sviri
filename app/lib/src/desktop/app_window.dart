import 'package:flutter/services.dart';

/// The window of the app, which `windows/runner/` answers for.
abstract final class AppWindow {
  static const _channel = MethodChannel('music_app/window');

  /// Covers the whole screen, with the taskbar, or goes back to how the window was.
  static Future<void> setFullScreen(bool on) async {
    try {
      await _channel.invokeMethod<void>('setFullScreen', on);
    } on MissingPluginException {
      // Only Windows can. Elsewhere it fills the window.
    }
  }
}
