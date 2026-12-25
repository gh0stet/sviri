import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../rust/api/firewall.dart';
import '../rust/api/library.dart';
import '../rust/api/sync.dart';
import '../settings.dart';
import 'desktop_player.dart';
import 'firewall.dart';

const _share = Setting('shareWithPhones', false);

/// For songs from phones. Empty as long as the user has not picked one.
const _phoneFolder = Setting('phoneFolder', '');

/// Shares the library with phones, as long as the user has it turned on.
class DesktopSync extends ChangeNotifier {
  DesktopSync(
    this._library,
    this._settings, {
    required this.dataDir,
    this.player,
    this.onLibraryChanged,
    this.firewall = const Firewall(),
  }) {
    if (on) unawaited(_start());
  }

  final MusicLibrary _library;
  final Settings _settings;
  final String dataDir;

  /// What phones control. Null in tests that do not play.
  final DesktopPlayer? player;

  /// A phone brought changes to playlists, ratings or plays, or there is a new folder.
  final VoidCallback? onLibraryChanged;

  final Firewall firewall;

  /// Whether the system lets phones connect, as of the last [checkFirewall].
  FirewallAccess access = FirewallAccess.open;
  bool _changingFirewall = false;

  SyncServer? _server;
  Timer? _codeExpires;
  bool _changing = false;

  /// The QR code to show, while a phone can pair.
  PairingQr? code;

  List<PairedPhone> phones = const [];

  /// Where songs from phones go. Null while sharing is off, or if there is no such folder now.
  String? phoneFolder;
  String? error;

  /// What the user wants, which is already true while the server still starts.
  bool get on => _settings.get(_share);
  bool get running => _server != null;

  Future<void> setOn(bool value) async {
    if (_changing || value == on) return;
    _settings.set(_share, value);
    await (value ? _start() : _stop());
  }

  Future<void> _start() async {
    _changing = true;
    error = null;
    notifyListeners();
    try {
      final chosen = _settings.get(_phoneFolder);
      final server = await SyncServer.start(
        library_: _library,
        dataDir: dataDir,
        name: Platform.localHostname,
        phoneFolder: chosen.isEmpty ? null : chosen,
      );
      server.events().listen(_onEvent);
      await player?.shareWith(server);
      _server = server;
      phones = server.phones();
      unawaited(refreshPhoneFolder());
      unawaited(checkFirewall());
    } on Object catch (e) {
      error = 'Phones cannot connect: $e';
      _settings.set(_share, false);
    } finally {
      _changing = false;
      notifyListeners();
    }
  }

  Future<void> _stop() async {
    final server = _server;
    _server = null;
    phoneFolder = null;
    _codeExpires?.cancel();
    code = null;
    _changing = true;
    notifyListeners();
    await server?.stop();
    server?.dispose();
    _changing = false;
    notifyListeners();
  }

  /// The folder becomes part of the library if it is not yet.
  Future<void> setPhoneFolder(String path) async {
    final server = _server;
    if (server == null) return;
    try {
      await server.setPhoneFolder(path: path);
      _settings.set(_phoneFolder, path);
      error = null;
    } on Object catch (e) {
      error = 'Could not use this folder: $e';
    }
    onLibraryChanged?.call();
    await refreshPhoneFolder();
  }

  /// Folders can be added and removed, and drives unplugged, so call this before showing it.
  Future<void> refreshPhoneFolder() async {
    try {
      phoneFolder = await _server?.phoneFolder();
    } on Object {
      phoneFolder = null;
    }
    notifyListeners();
  }

  Future<void> checkFirewall() async {
    if (!running) return;
    try {
      access = await firewall.access();
    } on Object {
      // Nothing is known then, and a false alarm would send the user the wrong way.
      access = FirewallAccess.open;
    }
    notifyListeners();
  }

  /// Windows asks the user for administrator rights first.
  Future<void> fixFirewall() async {
    if (_changingFirewall) return;
    _changingFirewall = true;
    error = null;
    try {
      if (!await firewall.allowPhones()) return;
      await checkFirewall();
      if (access == FirewallAccess.blocked) {
        error =
            'Windows still blocks phones. '
            'If an organization manages this computer, only it can change that.';
      }
    } on Object catch (e) {
      error = 'Could not change the firewall: $e';
    } finally {
      _changingFirewall = false;
      notifyListeners();
    }
  }

  void _onEvent(SyncServerEvent event) {
    if (event == SyncServerEvent.libraryChanged) {
      onLibraryChanged?.call();
      return;
    }
    final known = {for (final phone in phones) phone.id: phone};
    phones = _server?.phones() ?? const [];
    // The code works once, so it is of no use after a phone was added or came back.
    if (phones.any((phone) => known[phone.id] != phone)) _hideCode();
    notifyListeners();
  }

  /// Shows a code until a phone has used it or [stopPairing] is called.
  Future<void> startPairing() async {
    final server = _server;
    if (server == null) return;
    try {
      final code = await server.newPairingCode();
      if (server != _server) return;
      this.code = code;
      error = null;
      _codeExpires?.cancel();
      _codeExpires = Timer(Duration(milliseconds: code.expiresInMs), startPairing);
    } on Object catch (e) {
      error = 'Could not make a code: $e';
    }
    notifyListeners();
  }

  void stopPairing() {
    if (code == null) return;
    _server?.cancelPairing();
    _hideCode();
    notifyListeners();
  }

  void _hideCode() {
    _codeExpires?.cancel();
    code = null;
  }

  Future<void> remove(PairedPhone phone) async {
    final server = _server;
    if (server == null) return;
    try {
      await server.removePhone(id: phone.id);
      phones = server.phones();
    } on Object catch (e) {
      error = 'Could not remove ${phone.name}: $e';
    }
    notifyListeners();
  }
}
