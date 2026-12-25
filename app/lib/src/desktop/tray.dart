import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../library_model.dart';
import '../player.dart';
import '../settings.dart';

const _keepInTray = Setting('keepInTray', false);

/// Keeps the app running next to the clock while its window is closed, and starts it with Windows.
/// The icon and the entry that starts the app are made by `windows/runner/`, which answers here.
class Tray extends ChangeNotifier {
  Tray(this._player, this._settings) {
    _channel.setMethodCallHandler(_onCall);
    // Also when it is off, because Windows may have started the app in the tray before that.
    _send('setTray', keepInTray);
    _player.addListener(_showPlaying);
    _showPlaying();
    _lifecycle = AppLifecycleListener(onHide: _freeMemory);
    unawaited(_readStart());
  }

  static bool get supported => Platform.isWindows;
  static const _channel = MethodChannel('music_app/tray');

  final Player _player;
  final Settings _settings;
  late final AppLifecycleListener _lifecycle;
  (String, bool)? _shown;
  bool _disposed = false;

  /// Whether closing the window leaves the app running.
  bool get keepInTray => _settings.get(_keepInTray);

  /// Not among the settings, because the user can also change it in the Task Manager.
  bool startsWithWindows = false;

  String? error;

  void setKeepInTray(bool value) {
    _settings.set(_keepInTray, value);
    _send('setTray', value);
    notifyListeners();
  }

  Future<void> setStartWithWindows(bool value) async {
    error = null;
    try {
      await _channel.invokeMethod<void>('setStartWithWindows', value);
    } on PlatformException catch (e) {
      error = 'Could not change it: ${e.message}';
    }
    await _readStart();
  }

  Future<void> _readStart() async {
    startsWithWindows = await _channel.invokeMethod<bool>('startsWithWindows') ?? false;
    if (!_disposed) notifyListeners();
  }

  void _showPlaying() {
    final title = [?_player.artist, ?_player.title].where((part) => part.isNotEmpty).join(' - ');
    final now = (title, _player.playing);
    if (now == _shown) return;
    _shown = now;
    _send('setPlaying', [title, _player.playing]);
  }

  /// Covers are read again when the window comes back.
  void _freeMemory() => imageCache
    ..clear()
    ..clearLiveImages();

  Future<void> _onCall(MethodCall call) => switch (call.method) {
    'toggle' => _player.toggle(),
    'next' => _player.next(),
    'previous' => _player.previous(),
    _ => throw MissingPluginException(),
  };

  void _send(String method, Object argument) => unawaited(
    _channel.invokeMethod<void>(method, argument).catchError((Object e) {
      debugPrint('The tray did not answer: ${describeError(e)}');
    }),
  );

  @override
  void dispose() {
    _disposed = true;
    _lifecycle.dispose();
    _player.removeListener(_showPlaying);
    _channel.setMethodCallHandler(null);
    super.dispose();
  }
}
