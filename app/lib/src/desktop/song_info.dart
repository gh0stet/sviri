import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../library_model.dart';
import '../player.dart';
import '../rust/api/info.dart';
import '../rust/api/tags.dart';
import '../settings.dart';
import '../version.dart';

/// Whether other computers may be asked about songs at all. Off until the user agrees.
const _online = Setting('onlineInfo', false);
const _onlineLyrics = Setting('onlineLyrics', false);
const _wholeLibrary = Setting('onlineInfoWholeLibrary', false);

/// Finds missing song info online, keeps it until the user has decided, and writes it into the
/// songs. See `docs/online-info.md`.
class SongInfoFinder extends ChangeNotifier {
  SongInfoFinder(this._settings, {required this.model, required this.player, String? server})
    : _finder = InfoFinder(library_: model.library, version: appVersion, server: server) {
    _updates = _finder.progress().listen((update) {
      progress = update;
      notifyListeners();
      _readSoon();
    });
    // The start of the app has enough to do on an old computer.
    if (on && wholeLibrary) _start = Timer(const Duration(seconds: 30), _lookThroughLibrary);
  }

  final Settings _settings;
  final LibraryModel model;
  final Player player;
  final InfoFinder _finder;
  late final StreamSubscription<InfoProgress> _updates;
  Timer? _start;
  Timer? _read;
  bool _disposed = false;

  /// How far the search for the songs is that the user has chosen.
  InfoProgress progress = const InfoProgress(done: 0, total: 0, found: 0);

  /// What waits for the user.
  List<SongInfo> found = const [];

  /// What was written into songs, the latest first.
  List<SongInfo> filled = const [];

  /// Songs of the library that were never looked up. Null while that is not known.
  int? left;

  /// Songs that are being written, and how many are done. Null when there are none.
  (int, int)? writing;
  bool _stopWriting = false;

  bool get on => _settings.get(_online);
  bool get lyrics => _settings.get(_onlineLyrics);
  bool get wholeLibrary => _settings.get(_wholeLibrary);
  bool get searching => progress.done < progress.total;

  WantedInfo get _wanted => WantedInfo(info: true, lyrics: lyrics);

  void setOn(bool value) {
    _settings.set(_online, value);
    if (!value) _finder.stop();
    _lookThroughLibrary();
  }

  void setLyrics(bool value) {
    _settings.set(_onlineLyrics, value);
    _lookThroughLibrary();
  }

  void setWholeLibrary(bool value) {
    _settings.set(_wholeLibrary, value);
    _lookThroughLibrary();
  }

  void _lookThroughLibrary() {
    _start?.cancel();
    _finder.lookThroughLibrary(wanted: on && wholeLibrary ? _wanted : null);
    notifyListeners();
    unawaited(read());
  }

  void lookUp(Int64List tracks) {
    if (on && tracks.inner.isNotEmpty) _finder.lookUp(tracks: tracks, wanted: _wanted);
  }

  void stop() => _finder.stop();

  /// Not after every song: with a large library, there is a lot to read.
  void _readSoon() {
    if (!hasListeners) return;
    _read ??= Timer(const Duration(seconds: 1), () {
      _read = null;
      unawaited(read());
    });
    // The user waits for the last one.
    if (!searching) {
      _read?.cancel();
      _read = null;
      unawaited(read());
    }
  }

  Future<void> read() async {
    if (_disposed) return;
    final (found, filled, left) = await (
      _finder.found(),
      _finder.filled(),
      _finder.left(wanted: _wanted),
    ).wait;
    if (_disposed) return;
    this.found = found;
    this.filled = filled;
    this.left = left;
    notifyListeners();
  }

  /// Writes what was found into these songs. Returns why it did not work, for each song that failed.
  Future<List<String>> fill(List<int> tracks) => _write(
    tracks,
    begin: (track) => _finder.beginFill(track: track),
    end: (track, written) => _finder.endFill(track: track, written: written),
  );

  /// Takes what was written out of these songs again.
  Future<List<String>> undo(List<int> tracks) => _write(
    tracks,
    begin: (track) => _finder.beginUndo(track: track),
    end: (track, written) async {
      if (written) await _finder.endUndo(track: track);
    },
  );

  Future<List<String>> _write(
    List<int> tracks, {
    required Future<TagChanges?> Function(int track) begin,
    required Future<void> Function(int track, bool written) end,
  }) async {
    if (writing != null) return const [];
    if (model.busy) return const ['Wait until all songs are read'];
    final failed = <String>[];
    _stopWriting = false;
    for (final (index, track) in tracks.indexed) {
      if (_stopWriting || _disposed) break;
      writing = (index, tracks.length);
      notifyListeners();
      try {
        final changes = await begin(track);
        if (changes == null) continue;
        try {
          await player.editTags(track, changes);
        } on Object {
          await end(track, false);
          rethrow;
        }
        await end(track, true);
      } on Object catch (e) {
        final row = model.library.rows(ids: Int64List.fromList([track])).firstOrNull;
        failed.add('${row?.title ?? 'A song'}: ${describeError(e)}');
      }
    }
    if (_disposed) return failed;
    writing = null;
    await read();
    unawaited(model.reload());
    return failed;
  }

  void stopWriting() => _stopWriting = true;

  Future<void> dismiss(List<int> tracks) async {
    await _finder.dismiss(tracks: Int64List.fromList(tracks));
    await read();
  }

  @override
  void dispose() {
    _disposed = true;
    _start?.cancel();
    _read?.cancel();
    unawaited(_updates.cancel());
    _finder.dispose();
    super.dispose();
  }
}
