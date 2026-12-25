import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'library_model.dart';
import 'platform.dart';
import 'rust/api/sync.dart';

/// The phone's side of the pairing with a computer. All work happens in Rust, also while this is
/// gone. This shows its state and passes on what the user wants.
class PhoneLink extends ChangeNotifier {
  PhoneLink(this._sync, this._model) {
    _updates = _sync.updates().listen(_onState);
    _resumed = AppLifecycleListener(onResume: _sync.sync_);
    _sync.sync_();
  }

  final PhoneSync _sync;
  final LibraryModel _model;
  late final StreamSubscription<PhoneState> _updates;
  late final AppLifecycleListener _resumed;

  /// Null only for a moment after the start.
  PhoneState? state;

  /// Whether the file of a track is only on the computer.
  bool isElsewhere(int track) => _model.isElsewhere(track);

  bool get paired => state?.computer != null;

  void _onState(PhoneState next) {
    final last = state;
    state = next;
    if (last != null && next.listVersion != last.listVersion) {
      unawaited(_model.reload());
      unawaited(_model.loadPlaylists());
    } else if (last != null && next.trackVersion != last.trackVersion) {
      _model.refreshRows();
    }
    // Android stops the app soon after the screen is off, unless a service says what it is doing.
    final starts =
        (next.download != null && last?.download == null) ||
        (next.upload != null && last?.upload == null);
    if (starts) unawaited(Platform.keepDownloading());
    notifyListeners();
  }

  void syncNow() => _sync.sync_();

  /// Returns why it did not work, or null.
  Future<SyncProblem?> pair(String code) async =>
      _sync.pair(code: code, phoneName: await Platform.deviceName());

  Future<void> unpair() => _sync.unpair();

  Future<void> download(Int64List ids) => _sync.download(ids: ids);
  Future<void> downloadAll() => _sync.downloadAll();
  Future<void> removeDownloads(Int64List ids) => _sync.removeDownloads(ids: ids);
  Future<void> removeAllDownloads() => _sync.removeAllDownloads();
  Future<void> cancelDownloads() => _sync.cancelDownloads();

  /// Copies songs from this phone to the computer. Those that it has already are left out.
  Future<void> copyToComputer(Int64List ids) => _sync.copyToComputer(ids: ids);
  Future<void> copyAllToComputer() => _sync.copyAllToComputer();
  Future<void> doNotCopy(Int64List ids) => _sync.doNotCopy(ids: ids);
  Future<void> cancelCopying() => _sync.cancelCopying();

  @override
  void dispose() {
    _resumed.dispose();
    unawaited(_updates.cancel());
    super.dispose();
  }
}

/// Runs [action] and shows what went wrong, if anything.
Future<void> orShowError(BuildContext context, Future<void> Function() action) async {
  final messenger = ScaffoldMessenger.of(context);
  try {
    await action();
  } on Object catch (e) {
    messenger.showSnackBar(SnackBar(content: Text(errorText(e))));
  }
}

String errorText(Object e) => e is PlatformException ? e.message ?? e.code : '$e';
