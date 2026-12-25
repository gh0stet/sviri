import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show VoidCallback;
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../library_model.dart';
import '../player.dart';
import '../rust/api/library.dart';
import '../rust/api/player.dart' as rust;
import '../rust/api/sync.dart';
import '../rust/api/tags.dart';
import '../settings.dart';

/// The runner reads this one from the file too, before Dart has started.
const _volume = Setting('volume', 100.0);
const _keepScreenOn = Setting('keepScreenOn', false);
const _shuffle = Setting('shuffle', false);

/// Goes on with songs from the library when the queue is through.
const _autoplay = Setting('autoplay', true);

/// What follows a single song that is played from the whole library or from a search.
enum AfterSong { mix, list }

const _afterSong = Setting('afterSong', AfterSong.mix, AfterSong.values);
const _repeat = Setting('repeat', rust.PlayerRepeat.off, rust.PlayerRepeat.values);

/// Plays through the Rust player, which owns the queue.
class DesktopPlayer extends Player {
  DesktopPlayer(this._player, this._settings) {
    _player
      ..setLevelling(levelling: levelling)
      ..setKeepScreenOn(keep: keepScreenOn)
      ..setVolume(volume: volume)
      ..setShuffle(shuffle: shuffle)
      ..setRepeat(repeat: repeat)
      ..setAutoplay(on_: autoplay);
    _updates = _player.updates().listen(_onUpdate);
  }

  final rust.DesktopPlayer _player;
  final Settings _settings;
  late final StreamSubscription<rust.PlayerUpdate> _updates;

  /// The selected track, also while stopped. Null if it is not in the library, and its id is 0 if it
  /// is only on a phone.
  TrackRow? track;

  /// The selected song if it was opened from outside the library.
  rust.OtherSong? _otherSong;

  /// Ids of the queue's items in the order they play.
  List<int> queue = const [];

  /// Where the queue comes from, and which of its items are from autoplay.
  late rust.QueueInfo queueInfo = _player.queueInfo();

  /// Called when a queue was replaced that the user has worked on. [undoPlay] brings it back.
  VoidCallback? onQueueReplaced;

  /// The item of [track] in the queue.
  int? queueItem;

  @override
  int trackChanges = 0;
  final _queueRows = <int, TrackRow?>{};
  Timer? _errorTimer;
  bool muted = false;

  /// Ids of the phones that are connected now and can control this player.
  List<String> phones = const [];

  /// Runs for a moment after the user has moved a control here. What the player still says about
  /// it is older than that.
  Timer? _justSet;
  rust.PlayerUpdate? _last;

  @override
  bool playing = false;
  @override
  String? error;

  @override
  int? get trackId => track?.id == 0 ? null : track?.id;
  @override
  String? get title => track?.title ?? _otherSong?.title;
  @override
  String? get artist => track?.artist ?? _otherSong?.artist;
  String get artistOrFolder => track == null ? artist ?? '' : songBy(track!);
  @override
  String? get cover => track?.cover;

  double get volume => _settings.get(_volume);
  bool get shuffle => _settings.get(_shuffle);
  rust.PlayerRepeat get repeat => _settings.get(_repeat);

  @override
  Duration get duration =>
      Duration(milliseconds: _player.position().durationMs ?? track?.durationMs ?? 0);

  @override
  Duration get position => Duration(milliseconds: _player.position().positionMs);

  @override
  Future<void> playFrom(LibraryModel model, int index) async {
    final row = model.row(index);
    if (row == null) return;
    // An album or a playlist is meant as a whole. In the list of all songs only the one that was
    // clicked is meant.
    final whole =
        model.query.isEmpty &&
        (model.opened != null ||
            model.view == LibraryView.playlist ||
            model.view == LibraryView.folder);
    final name = switch (model) {
      LibraryModel(query: != '') => 'Search',
      LibraryModel(:final opened?) => opened.title,
      LibraryModel(view: LibraryView.playlist, :final playlist?) => playlist.name,
      LibraryModel(view: LibraryView.folder, :final folder) => folder.split('/').last,
      _ => 'Songs',
    };
    return whole
        ? _play(model.ids, index, name)
        : playSong(row, list: model.ids, index: index, from: name);
  }

  /// Plays one song of a [list] that is not meant as a whole, and then others like it, or the rest
  /// of the list if the user prefers that.
  Future<void> playSong(TrackRow song, {required Int64List list, int? index, String from = ''}) {
    if (autoplay && repeat != rust.PlayerRepeat.all && afterSong == AfterSong.mix) {
      return _play(Int64List.fromList([song.id]), 0, song.title, mix: true);
    }
    return _play(list, index ?? list.inner.indexOf(song.id), from);
  }

  /// [from] is what the songs are, such as the name of an album.
  Future<void> playIds(Int64List ids, {String from = ''}) => _play(ids, 0, from);

  /// Turns shuffle on, and starts with any of the songs.
  Future<void> playShuffled(Int64List ids, {String from = ''}) {
    if (!shuffle) toggleShuffle();
    return _play(ids, math.Random().nextInt(ids.length), from);
  }

  /// Plays a song, and then others like it, also if autoplay was off.
  Future<void> startMix(TrackRow song) {
    if (!autoplay) setAutoplay(true);
    if (repeat != rust.PlayerRepeat.off) _setRepeat(rust.PlayerRepeat.off);
    return _play(Int64List.fromList([song.id]), 0, song.title, mix: true);
  }

  Future<void> _play(Int64List ids, int start, String source, {bool mix = false}) =>
      _start(() async {
        final replaced = await _player.play(ids: ids, start: start, source: source, mix: mix);
        _readInfo();
        if (replaced) onQueueReplaced?.call();
      });

  Future<void> undoPlay() async {
    await _player.undoPlay();
    _readInfo();
  }

  /// The new songs can be announced before it is known what they are.
  void _readInfo() {
    if (_disposed) return;
    queueInfo = _player.queueInfo();
    notifyListeners();
  }

  /// Plays the songs in the folder of [file], starting with it. They need not be in the library.
  Future<void> openFile(String file) => _start(() => _player.openFile(file: file));

  /// Whether the app was started to play a file.
  bool get openedWithFile => _player.openedWithFile;

  Future<void> _start(Future<void> Function() play) async {
    _clearError();
    try {
      await play();
    } on Object catch (e) {
      error = 'Could not play this: $e';
      notifyListeners();
    }
  }

  /// Lets the phones of [server] control this player.
  Future<void> shareWith(SyncServer server) => server.sharePlayer(player: _player);

  Future<void> playNext(Int64List ids) => _player.playNext(ids: ids);
  Future<void> enqueue(Int64List ids) => _player.enqueue(ids: ids);

  /// The track of a queue item. Fast enough to call while building a row.
  TrackRow? queueRow(int item) => _queueRows.putIfAbsent(item, () => _player.queueRow(item: item));

  /// What to call a queue item, also when it is not in the library.
  String queueTitle(int item) =>
      queueRow(item)?.title ?? _player.queueFileName(item: item) ?? 'No longer in the queue';

  /// Reads the tracks again after their tags or ratings have changed.
  void refreshTracks() {
    _queueRows.clear();
    if (queueItem case final item?) track = queueRow(item) ?? track;
    notifyListeners();
  }

  Future<void> clearQueue() => _player.clearQueue();

  /// The tracks in the queue, in the order they play.
  Future<Int64List> queueTracks() => _player.queueTracks();

  @override
  Future<void> editTags(int track, TagChanges changes) =>
      _player.editTags(track: track, changes: changes);

  void jumpTo(int item) {
    _clearError();
    _player.jumpTo(item: item);
  }

  void removeFromQueue(int item) => _player.removeFromQueue(item: item);

  /// Makes a song that autoplay has picked one of the user's own.
  void keepInQueue(int item) => _player.keepInQueue(item: item);

  bool get autoplay => _settings.get(_autoplay);

  void setAutoplay(bool on) {
    _settings.set(_autoplay, on);
    _player.setAutoplay(on_: on);
    notifyListeners();
    // Picks at once, and not only with the next song.
    if (on) unawaited(setMixFilter(queueInfo.filter));
  }

  AfterSong get afterSong => _settings.get(_afterSong);

  void setAfterSong(AfterSong value) {
    _settings.set(_afterSong, value);
    notifyListeners();
  }

  Future<void> setMixFilter(rust.MixFilter filter) async {
    await _player.setMixFilter(filter: filter);
    _readInfo();
  }

  /// How loud a queue item is from beginning to end, each part from 0 to 1. Null if there is none, or
  /// if another one was asked for before it was done.
  Future<List<double>?> waveform(int item, int bars) async {
    final levels = await _player.waveform(item: item, bars: bars);
    // Hearing is not linear. Without this, all but the loudest parts look the same.
    return levels == null ? null : [for (final level in levels) math.pow(level, 0.7).toDouble()];
  }

  /// The current song's cover in its full size, still encoded. Null if there is none.
  Future<Uint8List?> picture() {
    final (item, small) = (queueItem, cover);
    if (item == null || small == null || small.isEmpty) return Future.value();
    if (_pictureOf != (item, small)) {
      _pictureOf = (item, small);
      _picture = _player.picture(item: item);
    }
    return _picture;
  }

  (int, String)? _pictureOf;
  Future<Uint8List?> _picture = Future.value();

  void moveInQueue(int item, int index) {
    // Shown at once. Waiting for the player would let the row jump back for a moment.
    queue = [...queue]
      ..remove(item)
      ..insert(index, item);
    notifyListeners();
    _player.moveInQueue(item: item, index: index);
  }

  @override
  Future<void> toggle() async {
    _clearError();
    _player.toggle();
  }

  @override
  Future<void> next() async {
    _clearError();
    _player.next();
  }

  @override
  Future<void> previous() async {
    _clearError();
    _player.previous();
  }

  @override
  Future<void> seek(Duration to) async {
    _player.seek(positionMs: to.inMilliseconds);
    notifyListeners();
  }

  /// 0 to 100. Moving the volume ends muting.
  void setVolume(double value) {
    _settings.set(_volume, value.clamp(0, 100).toDouble());
    _player.setVolume(volume: volume);
    _keepSettings();
    if (muted) setMuted(false);
    notifyListeners();
  }

  void setMuted(bool value) {
    muted = value;
    _player.setMuted(muted: value);
    _keepSettings();
    notifyListeners();
  }

  @override
  rust.Levelling get levelling => _settings.get(levellingSetting);

  @override
  void setLevelling(rust.Levelling value) {
    _settings.set(levellingSetting, value);
    _player.setLevelling(levelling: value);
    notifyListeners();
  }

  /// Whether this is a laptop that sleeps on battery while music plays, unless its screen stays on.
  late final bool needsScreen = _player.needsScreen;

  /// While music plays on battery.
  bool get keepScreenOn => _settings.get(_keepScreenOn);

  void setKeepScreenOn(bool value) {
    _settings.set(_keepScreenOn, value);
    _player.setKeepScreenOn(keep: value);
    notifyListeners();
  }

  void toggleShuffle() {
    _settings.set(_shuffle, !shuffle);
    _player.setShuffle(shuffle: shuffle);
    _keepSettings();
    notifyListeners();
  }

  /// Off, then the whole queue, then one track.
  void cycleRepeat() =>
      _setRepeat(rust.PlayerRepeat.values[(repeat.index + 1) % rust.PlayerRepeat.values.length]);

  void _setRepeat(rust.PlayerRepeat value) {
    _settings.set(_repeat, value);
    _player.setRepeat(repeat: repeat);
    _keepSettings();
    notifyListeners();
  }

  void _keepSettings() {
    _justSet?.cancel();
    _justSet = Timer(const Duration(milliseconds: 500), () {
      _justSet = null;
      _takeSettings();
      notifyListeners();
    });
  }

  /// Takes over what a phone has changed.
  void _takeSettings() {
    final update = _last;
    if (update == null || _justSet != null) return;
    muted = update.muted;
    if ((update.volume, update.shuffle, update.repeat) == (volume, shuffle, repeat)) return;
    _settings
      ..set(_volume, update.volume)
      ..set(_shuffle, update.shuffle)
      ..set(_repeat, update.repeat);
  }

  void _clearError() {
    _errorTimer?.cancel();
    error = null;
  }

  bool _disposed = false;

  @override
  void dispose() {
    _disposed = true;
    _errorTimer?.cancel();
    _justSet?.cancel();
    unawaited(_updates.cancel());
    _player.dispose();
    super.dispose();
  }

  void _onUpdate(rust.PlayerUpdate update) {
    playing = update.state == rust.PlayState.playing;
    track = update.track;
    _otherSong = update.otherSong;
    queueItem = update.queueItem;
    phones = update.phones;
    _last = update;
    _takeSettings();
    if (update.queueChanged) {
      queue = _player.queue().inner;
      queueInfo = _player.queueInfo();
      _queueRows.clear();
    }
    if (update.tracksChanged) {
      trackChanges++;
      _queueRows.clear();
    }
    if (update.error != null) {
      error = update.error;
      _errorTimer?.cancel();
      // The player has moved on to the next track, or it has stopped and the error says why.
      _errorTimer = Timer(const Duration(seconds: 10), () {
        if (!playing) return;
        error = null;
        notifyListeners();
      });
    }
    notifyListeners();
  }
}

/// Songs without tags are easier to tell apart by their folder than by an empty space.
String songBy(TrackRow track) => track.artist.isEmpty ? track.folder : track.artist;
