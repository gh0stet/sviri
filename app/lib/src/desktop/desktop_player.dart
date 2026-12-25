import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../library_model.dart';
import '../player.dart';
import '../rust/api/library.dart';
import '../rust/api/player.dart' as rust;
import '../rust/api/sync.dart';
import '../rust/api/tags.dart';
import 'settings.dart';

/// Plays through the Rust player, which owns the queue.
class DesktopPlayer extends Player {
  DesktopPlayer(this._player, this._settings) {
    _player
      ..setVolume(volume: _settings.volume)
      ..setShuffle(shuffle: _settings.shuffle)
      ..setRepeat(repeat: _settings.repeat);
    _updates = _player.updates().listen(_onUpdate);
  }

  final rust.DesktopPlayer _player;
  final Settings _settings;
  late final StreamSubscription<rust.PlayerUpdate> _updates;

  /// The selected track, also while stopped. Its id is 0 if it is only on a phone.
  TrackRow? track;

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
  String? get title => track?.title;
  @override
  String? get artist => track?.artist;
  @override
  String? get cover => track?.cover;

  double get volume => _settings.volume;
  bool get shuffle => _settings.shuffle;
  rust.PlayerRepeat get repeat => _settings.repeat;

  @override
  Duration get duration =>
      Duration(milliseconds: _player.position().durationMs ?? track?.durationMs ?? 0);

  @override
  Duration get position => Duration(milliseconds: _player.position().positionMs);

  @override
  Future<void> playFrom(LibraryModel model, int index) => playIds(model.ids, start: index);

  Future<void> playIds(Int64List ids, {int start = 0}) async {
    _clearError();
    try {
      await _player.play(ids: ids, start: start);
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
    _settings
      ..volume = value.clamp(0, 100)
      ..save();
    _player.setVolume(volume: _settings.volume);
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

  void toggleShuffle() {
    _settings
      ..shuffle = !shuffle
      ..save();
    _player.setShuffle(shuffle: shuffle);
    _keepSettings();
    notifyListeners();
  }

  /// Off, then the whole queue, then one track.
  void cycleRepeat() {
    _settings
      ..repeat = rust.PlayerRepeat.values[(repeat.index + 1) % rust.PlayerRepeat.values.length]
      ..save();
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
      ..volume = update.volume
      ..shuffle = update.shuffle
      ..repeat = update.repeat
      ..save();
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
