import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'library_model.dart';
import 'platform.dart';
import 'player.dart';
import 'rust/api/library.dart';
import 'rust/api/player.dart' show Levelling, PlayerRepeat;
import 'rust/api/tags.dart';
import 'settings.dart';

/// Mirror of the native player in `PlaybackService.kt`. The native side owns the queue and keeps
/// playing when Flutter is gone, so this class only sends commands and shows what it is told.
class AndroidPlayer extends Player {
  AndroidPlayer(this.library, this._settings) {
    _events.receiveBroadcastStream().listen(
      _onEvent,
      onError: (Object e) {
        error = '$e';
        notifyListeners();
      },
    );
  }

  final MusicLibrary library;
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

  /// The list that was last sent, to tell a jump in it from another list.
  Int64List? _list;

  /// What plays here and is up next, also from before this app was opened. Empty for test tracks.
  List<int> queueIds = const [];
  int queueIndex = 0;

  /// The order from before the queue was shuffled.
  List<int>? _unshuffled;
  int? _queueVersion;

  /// What the queue was started from, such as the name of an album.
  String source = '';
  PlayerRepeat repeat = PlayerRepeat.off;

  /// Stays on for the next list.
  bool shuffle = false;

  /// Of all music on this phone, 0 to 100.
  double volume = 0;

  /// What this phone can be heard from now.
  List<PhoneOutput> outputs = const [];
  PhoneOutput? get output => outputs.where((output) => output.used).firstOrNull;

  Future<void> useOutput(PhoneOutput output) => _commands.invokeMethod('useOutput', output.id);

  /// Android does not say when the user picks another one outside of this app.
  Future<void> refreshOutputs() => _commands.invokeMethod('refreshOutputs');

  @override
  Duration get position {
    final now = _advancing ? _position + _sinceEvent.elapsed : _position;
    return now > duration ? duration : now;
  }

  @override
  Future<void> playFrom(LibraryModel model, int index) async {
    if (!model.showsTestLibrary) return playSongs(model.ids, index);
    error = null;
    // Test tracks have ids of another library.
    if (identical(_list, model.ids)) return _commands.invokeMethod('jumpTo', index);
    await _commands.invokeMethod<void>('setQueue', {
      ..._fields(await model.queueItems(model.ids)),
      'ids': Int64List(0).inner,
      'levelling': levelling.name,
      'index': index,
    });
    _list = model.ids;
  }

  /// Plays those of [ids] that are on this phone, from [index] on. [movedAt] is how far the song was
  /// on the device that played it before.
  Future<void> playSongs(
    Int64List ids,
    int index, {
    String source = '',
    bool shuffled = false,
    ({int positionMs, bool playing})? movedAt,
  }) async {
    error = null;
    if (movedAt != null) _list = null;
    if (shuffled) {
      shuffle = true;
      _list = null;
    }
    // The queue is only sent when the list changed. Otherwise a tap is just a jump.
    if (identical(_list, ids) && !shuffle && _unshuffled == null) {
      // Not there if it was downloaded since. Twice if it is in a playlist twice.
      final song = ids.inner[index];
      final place = queueIds.indexOf(song);
      if (place >= 0 && queueIds.lastIndexOf(song) == place) {
        return _commands.invokeMethod('jumpTo', place);
      }
    }
    // Songs that are only on the computer play there, not here.
    final here = await library.playableOffline(ids: ids);
    if (here.isEmpty) return;
    final playable = here.inner.toSet();
    var start = ids.inner.take(index).where(playable.contains).length;
    if (start >= here.length) start = 0;
    List<int> queue = here.inner;
    List<int>? unshuffled;
    if (shuffle) {
      unshuffled = queue;
      queue = _shuffled(queue, start);
      start = 0;
    }
    final items = await library.queueItems(ids: Int64List.fromList(queue));
    await _commands.invokeMethod<void>('setQueue', {
      ..._fields(items),
      'levelling': levelling.name,
      'index': start,
      'source': source,
      'positionMs': ?movedAt?.positionMs,
      'playing': ?movedAt?.playing,
      'unshuffled': unshuffled == null ? null : Int64List.fromList(unshuffled).inner,
    });
    _list = ids;
    queueIds = items.ids.inner;
    _unshuffled = unshuffled;
    this.source = source;
  }

  /// The song at [first], then the others in random order.
  static List<int> _shuffled(List<int> ids, int first) => [
    ids[first],
    ...([...ids]
      ..removeAt(first)
      ..shuffle()),
  ];

  /// Changes what is up next while the current song, now at [index], plays on.
  Future<void> _change(List<int> ids, int index, {List<int>? unshuffled}) async {
    final items = await library.queueItems(ids: Int64List.fromList(ids));
    await _commands.invokeMethod<void>('changeQueue', {
      ..._fields(items),
      // Songs that are gone from the library are left out.
      'index': items.ids.length == ids.length ? index : items.ids.inner.indexOf(ids[index]),
      'unshuffled': unshuffled == null ? null : Int64List.fromList(unshuffled).inner,
    });
    _list = null;
    queueIds = items.ids.inner;
    queueIndex = index;
    _unshuffled = unshuffled;
    shuffle = unshuffled != null;
    notifyListeners();
  }

  Future<void> toggleShuffle() async {
    if (queueIds.isEmpty) {
      shuffle = !shuffle;
      return notifyListeners();
    }
    final current = queueIds[queueIndex];
    if (_unshuffled case final order?) {
      return _change(order, max(order.indexOf(current), 0));
    }
    await _change(_shuffled(queueIds, queueIndex), 0, unshuffled: queueIds);
  }

  Future<void> setRepeat(PlayerRepeat value) async {
    repeat = value;
    notifyListeners();
    await _commands.invokeMethod<void>('repeat', value.name);
  }

  Future<void> setVolume(double value) async {
    volume = value;
    notifyListeners();
    await _commands.invokeMethod<void>('volume', value);
  }

  /// Puts songs right behind the current one, or at the end. Plays them if there is no queue.
  Future<void> addToQueue(Int64List ids, {required bool next}) async {
    if (queueIds.isEmpty) return playSongs(ids, 0);
    final here = (await library.playableOffline(ids: ids)).inner;
    final order = _unshuffled;
    List<int> added(List<int> queue, int current) {
      final at = next ? current + 1 : queue.length;
      return [...queue.take(at), ...here, ...queue.skip(at)];
    }

    await _change(
      added(queueIds, queueIndex),
      queueIndex,
      unshuffled: order == null ? null : added(order, order.indexOf(queueIds[queueIndex])),
    );
  }

  /// Takes a place out of the queue. Not the current one.
  Future<void> removeFromQueue(int place) async {
    if (place == queueIndex) return;
    final song = queueIds[place];
    await _change(
      [...queueIds]..removeAt(place),
      place < queueIndex ? queueIndex - 1 : queueIndex,
      unshuffled: _unshuffled == null ? null : ([..._unshuffled!]..remove(song)),
    );
  }

  /// Moves a song that is up next to another place behind the current one.
  Future<void> moveInQueue(int from, int to) async {
    final queue = [...queueIds];
    queue.insert(to, queue.removeAt(from));
    // Shown at once. Waiting for Android would let the rows jump back for a moment.
    queueIds = queue;
    notifyListeners();
    await _change(queue, queueIndex, unshuffled: _unshuffled);
  }

  /// Only the current song stays.
  Future<void> clearQueue() =>
      queueIds.isEmpty ? Future.value() : _change([queueIds[queueIndex]], 0);

  Future<void> jumpInQueue(int place) => _commands.invokeMethod('jumpTo', place);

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
      Platform.requestWriteAccess((await library.queueItems(ids: tracks)).paths);

  @override
  Future<void> editTags(int track, TagChanges changes) async =>
      library.editOpenSong(track: track, descriptor: await _open(track), changes: changes);

  /// Undoes an edit that was cut short.
  Future<void> repair(int track) async =>
      library.repairOpenSong(track: track, descriptor: await _open(track));

  Future<int> _open(int track) async {
    final song = await library.queueItems(ids: Int64List.fromList([track]));
    return Platform.openSong(song.paths.single);
  }

  @override
  Future<void> finishEdits(Int64List tracks) async {
    await Platform.closeSong();
    await _commands.invokeMethod<void>(
      'updateTracks',
      _fields(await library.queueItems(ids: tracks)),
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
    if (duration == Duration.zero && trackId != null) duration = _durationOf(trackId!);
    _position = Duration(milliseconds: map['positionMs']! as int);
    _sinceEvent
      ..reset()
      ..start();
    queueIndex = map['index'] as int? ?? 0;
    source = map['source'] as String? ?? '';
    repeat = PlayerRepeat.values.asNameMap()[map['repeat']] ?? repeat;
    volume = map['volume'] as double? ?? volume;
    if (map['outputs'] case final List<Object?> list) {
      outputs = [
        for (final output in list.cast<Map<Object?, Object?>>())
          PhoneOutput(
            id: output['id']! as int,
            kind: PhoneOutputKind.values.byName(output['kind']! as String),
            name: output['name'] as String?,
            used: output['used']! as bool,
          ),
      ];
    }
    if (map['queue'] case final int version when version != _queueVersion) {
      final first = _queueVersion == null;
      _queueVersion = version;
      if (first) unawaited(title == null ? _restoreQueue() : _readQueue());
    }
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

  /// Learns about a queue that is older than this app window.
  Future<void> _readQueue() async {
    final queue = await _commands.invokeMapMethod<String, Object?>('queue');
    if (queue == null || queueIds.isNotEmpty) return;
    queueIds = queue['ids']! as List<int>;
    _unshuffled = queue['unshuffled'] as List<int>?;
    shuffle = _unshuffled != null;
    notifyListeners();
  }

  /// Android does not know it before it opens the song.
  Duration _durationOf(int track) {
    if (track != _measured.$1) {
      final row = library.rows(ids: Int64List.fromList([track])).firstOrNull;
      _measured = (track, Duration(milliseconds: row?.durationMs ?? 0));
    }
    return _measured.$2;
  }

  (int?, Duration) _measured = (null, Duration.zero);

  /// Shows what played when the app was closed, ready to go on.
  Future<void> _restoreQueue() async {
    final last = await _commands.invokeMapMethod<String, Object?>('lastQueue');
    if (last == null || queueIds.isNotEmpty) return;
    final ids = Int64List.fromList(last['ids']! as List<int>);
    final index = last['index']! as int;
    final here = (await library.playableOffline(ids: ids)).inner;
    // Without the song that played, the rest would start somewhere the user has never been.
    if (index >= ids.length || !here.contains(ids.inner[index]) || queueIds.isNotEmpty) return;
    final known = here.toSet();
    final items = await library.queueItems(ids: Int64List.fromList(here));
    if (queueIds.isNotEmpty) return;
    final unshuffled = (last['unshuffled'] as List<int>?)?.where(known.contains).toList();
    source = last['source']! as String;
    await _commands.invokeMethod<void>('setQueue', {
      ..._fields(items),
      'levelling': levelling.name,
      'index': ids.inner.take(index).where(known.contains).length,
      'source': source,
      'positionMs': last['positionMs'],
      'playing': false,
      'ready': false,
      'unshuffled': unshuffled == null ? null : Int64List.fromList(unshuffled).inner,
    });
    queueIds = items.ids.inner;
    _unshuffled = unshuffled;
    shuffle = unshuffled != null;
    notifyListeners();
  }

  /// Moves plays that the native side has counted to the library.
  Future<void> _record(List<int> plays) async {
    if (_recording) return;
    _recording = true;
    try {
      for (var i = 0; i + 1 < plays.length; i += 2) {
        try {
          await library.recordPlay(track: plays[i], playedAtMs: plays[i + 1]);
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

enum PhoneOutputKind { speaker, bluetooth, wired, usb, hdmi }

/// A speaker or headphones, of this phone or connected to it.
class PhoneOutput {
  const PhoneOutput({required this.id, required this.kind, required this.name, required this.used});

  final int id;
  final PhoneOutputKind kind;

  /// What it calls itself. Null for what is built in or plugged in.
  final String? name;

  /// The music of this phone comes from it.
  final bool used;

  String get title => switch (kind) {
    PhoneOutputKind.speaker => 'Phone speaker',
    PhoneOutputKind.bluetooth => name ?? 'Bluetooth',
    PhoneOutputKind.wired => 'Headphones',
    PhoneOutputKind.usb => name ?? 'USB',
    PhoneOutputKind.hdmi => 'HDMI',
  };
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
