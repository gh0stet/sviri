import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'library_model.dart';
import 'platform.dart';
import 'player.dart';
import 'rust/api/library.dart';
import 'rust/api/player.dart' show Levelling;
import 'rust/api/tags.dart';
import 'settings.dart';

/// Mirror of the native player in `PlaybackService.kt`. The native side owns the queue and keeps
/// playing when Flutter is gone, so this class only sends commands and shows what it is told.
class AndroidPlayer extends Player {
  AndroidPlayer(this._library, this._settings) {
    _events.receiveBroadcastStream().listen(
      _onEvent,
      onError: (Object e) {
        error = '$e';
        notifyListeners();
      },
    );
  }

  final MusicLibrary _library;
  final Settings _settings;

  static const _commands = MethodChannel('music_app/player');
  static const _events = EventChannel('music_app/player_events');

  @override
  bool playing = false;
  bool _advancing = false;
  @override
  int? trackId;
  @override
  String? title;
  @override
  String? artist;
  @override
  String? cover;
  @override
  String? error;
  @override
  Duration duration = Duration.zero;
  Duration _position = Duration.zero;
  final _sinceEvent = Stopwatch();

  /// Result of the last time the screen was off during playback.
  LockReport? lockReport;

  @override
  int trackChanges = 0;
  bool _recording = false;

  /// The list that the queue was made of, and those of its songs that are in the queue.
  Int64List? _list;
  List<int> _queue = const [];

  @override
  Duration get position {
    final now = _advancing ? _position + _sinceEvent.elapsed : _position;
    return now > duration ? duration : now;
  }

  @override
  Future<void> playFrom(LibraryModel model, int index) async {
    error = null;
    final list = model.ids;
    // The queue is only sent when the list changed. Otherwise a tap is just a jump.
    if (identical(_list, list)) {
      if (_queue.length == list.length) return _commands.invokeMethod('jumpTo', index);
      // Not there if it was downloaded since. Twice if it is in a playlist twice.
      final place = _queue.indexOf(list.inner[index]);
      if (place >= 0 && _queue.lastIndexOf(list.inner[index]) == place) {
        return _commands.invokeMethod('jumpTo', place);
      }
    }
    var (queue, start) = (list, index);
    if (!model.showsTestLibrary) {
      // Songs that are only on the computer play there, not here.
      queue = await _library.playableOffline(ids: list);
      final here = queue.inner.toSet();
      start = list.inner.take(index).where(here.contains).length;
    }
    final items = await model.queueItems(queue);
    await _commands.invokeMethod<void>('setQueue', {
      ..._fields(items),
      // Test tracks have ids of another library.
      if (model.showsTestLibrary) 'ids': Int64List(0).inner,
      'levelling': levelling.name,
      'index': start,
    });
    _list = list;
    _queue = queue.inner;
  }

  /// What plays and is up next, also from before this app was opened. Null if there is nothing
  /// from the library.
  Future<({Int64List ids, int index, int positionMs})?> queue() async {
    final queue = await _commands.invokeMapMethod<String, Object>('queue');
    if (queue == null) return null;
    return (
      ids: Int64List.fromList(queue['ids']! as List<int>),
      index: queue['index']! as int,
      positionMs: queue['positionMs']! as int,
    );
  }

  Future<void> pause() => _commands.invokeMethod('pause');

  static Map<String, Object> _fields(QueueItems items) => {
    'ids': items.ids.inner,
    'paths': items.paths,
    'titles': items.titles,
    'artists': items.artists,
    'covers': items.covers,
    'trackGains': items.trackGains,
    'albumGains': items.albumGains,
  };

  @override
  Future<bool> prepareEdits(Int64List tracks) async =>
      Platform.requestWriteAccess((await _library.queueItems(ids: tracks)).paths);

  @override
  Future<void> editTags(int track, TagChanges changes) async =>
      _library.editOpenSong(track: track, descriptor: await _open(track), changes: changes);

  /// Undoes an edit that was cut short.
  Future<void> repair(int track) async =>
      _library.repairOpenSong(track: track, descriptor: await _open(track));

  Future<int> _open(int track) async {
    final song = await _library.queueItems(ids: Int64List.fromList([track]));
    return Platform.openSong(song.paths.single);
  }

  @override
  Future<void> finishEdits(Int64List tracks) async {
    await Platform.closeSong();
    await _commands.invokeMethod<void>(
      'updateTracks',
      _fields(await _library.queueItems(ids: tracks)),
    );
    trackChanges++;
    notifyListeners();
  }

  @override
  Future<void> toggle() => _commands.invokeMethod('toggle');
  @override
  Future<void> next() => _commands.invokeMethod('next');
  @override
  Future<void> previous() => _commands.invokeMethod('previous');
  @override
  Future<void> seek(Duration to) => _commands.invokeMethod('seek', to.inMilliseconds);

  @override
  Levelling get levelling => _settings.get(levellingSetting);

  @override
  void setLevelling(Levelling value) {
    _settings.set(levellingSetting, value);
    unawaited(_commands.invokeMethod<void>('setLevelling', value.name));
    notifyListeners();
  }

  void _onEvent(dynamic event) {
    final map = event as Map<Object?, Object?>;
    playing = map['playing']! as bool;
    _advancing = map['advancing']! as bool;
    trackId = map['trackId'] as int?;
    title = map['title'] as String?;
    artist = map['artist'] as String?;
    cover = map['cover'] as String?;
    error = map['error'] as String?;
    duration = Duration(milliseconds: map['durationMs']! as int);
    _position = Duration(milliseconds: map['positionMs']! as int);
    _sinceEvent
      ..reset()
      ..start();
    if (map['lock'] case final Map<Object?, Object?> lock) {
      lockReport = LockReport(
        locked: Duration(milliseconds: lock['lockedMs']! as int),
        silent: Duration(milliseconds: lock['silentMs']! as int),
        glitches: lock['glitches']! as int,
        killed: lock['killed']! as bool,
      );
    }
    if (map['plays'] case final List<int> plays when plays.isNotEmpty) unawaited(_record(plays));
    notifyListeners();
  }

  /// Moves plays that the native side has counted to the library.
  Future<void> _record(List<int> plays) async {
    if (_recording) return;
    _recording = true;
    try {
      for (var i = 0; i + 1 < plays.length; i += 2) {
        try {
          await _library.recordPlay(track: plays[i], playedAtMs: plays[i + 1]);
        } on Object catch (e) {
          // The song may be gone from the library by now.
          debugPrint('Could not record a play: $e');
        }
      }
      await _commands.invokeMethod<void>('playsRecorded', plays.length);
    } finally {
      _recording = false;
    }
    trackChanges++;
    notifyListeners();
  }
}

class LockReport {
  const LockReport({
    required this.locked,
    required this.silent,
    required this.glitches,
    required this.killed,
  });

  /// How long the screen was off.
  final Duration locked;

  /// How much of that time nothing played.
  final Duration silent;

  /// Times the audio output ran out of data, which is heard as a click or a gap.
  final int glitches;

  /// Android ended the app while the screen was off.
  final bool killed;
}
