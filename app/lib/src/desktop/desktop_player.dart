import 'dart:async';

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
const _repeat = Setting('repeat', rust.PlayerRepeat.off, rust.PlayerRepeat.values);

/// Plays through the Rust player, which owns the queue.
class DesktopPlayer extends Player {
  DesktopPlayer(this._player, this._settings) {
    _player
      ..setLevelling(levelling: levelling)
      ..setKeepScreenOn(keep: keepScreenOn)
      ..setVolume(volume: volume)
      ..setShuffle(shuffle: shuffle)
      ..setRepeat(repeat: repeat);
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
  Future<void> playFrom(LibraryModel model, int index) => playIds(model.ids, start: index);

  Future<void> playIds(Int64List ids, {int start = 0}) =>
      _start(() => _player.play(ids: ids, start: start));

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

  /// Writes tags into the file of a track. If this fails, the song is as it was.
  Future<void> editTags(int track, TagChanges changes) =>
      _player.editTags(track: track, changes: changes);

  void jumpTo(int item) {
    _clearError();
    _player.jumpTo(item: item);
  }

  void removeFromQueue(int item) => _player.removeFromQueue(item: item);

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
  void cycleRepeat() {
    _settings.set(
      _repeat,
      rust.PlayerRepeat.values[(repeat.index + 1) % rust.PlayerRepeat.values.length],
    );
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

  @override
  void dispose() {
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
