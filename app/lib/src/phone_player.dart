import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'android_player.dart';
import 'library_model.dart';
import 'phone_link.dart';
import 'player.dart';
import 'rust/api/player.dart' show Levelling, PlayerRepeat;
import 'rust/api/sync.dart';
import 'rust/api/tags.dart';

/// What the phone app shows and controls: the player on the computer while the phone is its
/// remote, and the phone's own player otherwise.
class PhonePlayer extends Player {
  PhonePlayer(this.here, this._sync, this._link) {
    here.addListener(_onHere);
    _updates = _sync.computerUpdates().listen(_onComputer);
    _lifecycle = AppLifecycleListener(
      onShow: () => _sync.setVisible(visible: true),
      onHide: () => _sync.setVisible(visible: false),
    );
    _sync.setVisible(visible: true);
  }

  /// The player on this phone.
  final AndroidPlayer here;
  final PhoneSync _sync;
  final PhoneLink _link;
  late final StreamSubscription<ComputerState> _updates;
  late final AppLifecycleListener _lifecycle;

  ComputerState? _state;
  final _sinceUpdate = Stopwatch();
  final _notices = StreamController<String>.broadcast();

  /// Things for the user to read, such as why a tap did nothing.
  Stream<String> get notices => _notices.stream;

  bool get paired => _link.paired;
  String get computerName => _link.state?.computer ?? 'your computer';
  ComputerLink get computerLink => _state?.link ?? ComputerLink.off;

  /// Whether taps on songs play them on the computer, as soon as it is there.
  bool get computerPicked => _state?.picked ?? true;

  /// Whether a tap on any song plays it on the computer right now.
  bool get playsOnComputer => computerPicked && computerLink == ComputerLink.connected;

  /// The player on the computer, if that is what this controls. Null means it is [here].
  ComputerPlayer? get computer => switch (_state) {
    ComputerState(active: true, :final player?) when player.song != null => player,
    _ => null,
  };

  @override
  bool get playing => computer?.playing ?? here.playing;
  @override
  int? get trackId => computer == null ? here.trackId : computer!.song!.trackId;
  @override
  String? get title => computer?.song!.title ?? here.title;
  @override
  String? get artist => computer?.song!.artist ?? here.artist;
  @override
  String? get cover => computer == null ? here.cover : computer!.song!.cover;
  @override
  String? get error => computer == null
      ? here.error
      : computerLink == ComputerLink.connected
      ? null
      : 'Out of reach, trying again';
  @override
  int get trackChanges => here.trackChanges;

  @override
  Duration get duration => switch (computer) {
    null => here.duration,
    final computer => Duration(milliseconds: computer.song!.durationMs),
  };

  @override
  Duration get position {
    final computer = this.computer;
    if (computer == null) return here.position;
    final last = Duration(milliseconds: computer.positionMs);
    final now = computer.moving ? last + _sinceUpdate.elapsed : last;
    return now > duration ? duration : now;
  }

  void _onHere() {
    _sync.setPlayingHere(playing: here.playing);
    notifyListeners();
  }

  void _onComputer(ComputerState next) {
    final last = _state;
    _state = next;
    _sinceUpdate
      ..reset()
      ..start();
    // The first state can still have a notice from before this screen was there.
    if (last != null && next.noticeNumber != last.noticeNumber) _tell(next.notice);
    notifyListeners();
  }

  void _tell(String? text) {
    if (text != null) _notices.add(text);
  }

  /// Says what went wrong instead of throwing.
  Future<void> _attempt(FutureOr<void> Function() action) async {
    try {
      await action();
    } on Object catch (e) {
      _tell(describeError(e));
    }
  }

  @override
  Future<void> playFrom(LibraryModel model, int index) => _attempt(() async {
    if (model.showsTestLibrary) {
      // The computer has never heard of these.
      _sync.pickComputer(computer: false);
      return here.playFrom(model, index);
    }
    final onlyThere = model.isElsewhere(model.ids.inner[index]);
    final connected = computerLink == ComputerLink.connected;
    if (connected && (onlyThere || computerPicked)) {
      return _startOnComputer(model.ids, index);
    }
    if (!onlyThere) return here.playFrom(model, index);
    _tell(
      computerLink == ComputerLink.tooOld
          ? 'This song is only on $computerName. Update Music there to play it from here.'
          : 'This song is only on $computerName, which cannot be reached now.',
    );
  });

  /// Plays the whole list on screen. Out of reach of the computer, that is what this phone has of it.
  Future<void> playAll(LibraryModel model) => _attempt(() async {
    if (!playsOnComputer && !model.showsTestLibrary) {
      final offline = await model.library.playableOffline(ids: model.ids);
      if (offline.isNotEmpty) return here.playFrom(model, 0);
    }
    await playFrom(model, 0);
  });

  Future<void> _startOnComputer(Int64List ids, int index, {int? movedAtMs}) async {
    await _sync.startOnComputer(ids: ids, index: index, movedAtMs: movedAtMs);
    if (here.playing) await here.pause();
  }

  /// Makes the computer the place where music plays. What this phone plays goes on there.
  Future<void> pickComputer() => _attempt(() async {
    if (here.playing && computerLink == ComputerLink.connected) {
      final queue = await here.queue();
      if (queue != null) {
        return _startOnComputer(queue.ids, queue.index, movedAtMs: queue.positionMs);
      }
    }
    _sync.pickComputer(computer: true);
  });

  /// The computer goes on with what it plays.
  void pickHere() => _sync.pickComputer(computer: false);

  Future<void> playNextOnComputer(Int64List ids) =>
      _attempt(() => _sync.playNextOnComputer(ids: ids));
  Future<void> enqueueOnComputer(Int64List ids) =>
      _attempt(() => _sync.enqueueOnComputer(ids: ids));

  @override
  Future<void> toggle() => computer == null ? here.toggle() : _attempt(_sync.computerToggle);
  @override
  Future<void> next() => computer == null ? here.next() : _attempt(_sync.computerNext);
  @override
  Future<void> previous() => computer == null ? here.previous() : _attempt(_sync.computerPrevious);
  @override
  Future<void> seek(Duration to) => computer == null
      ? here.seek(to)
      : _attempt(() => _sync.computerSeek(positionMs: to.inMilliseconds));

  /// For songs that play on this phone. The computer has its own setting.
  @override
  Levelling get levelling => here.levelling;
  @override
  void setLevelling(Levelling value) => here.setLevelling(value);

  // Only songs that are on this phone alone are edited here, whatever plays on the computer.
  @override
  Future<bool> prepareEdits(Int64List tracks) => here.prepareEdits(tracks);
  @override
  Future<void> editTags(int track, TagChanges changes) => here.editTags(track, changes);
  @override
  Future<void> finishEdits(Int64List tracks) => here.finishEdits(tracks);

  /// 0 to 100. Only for the computer: the phone has its own volume keys.
  Future<void> setVolume(double volume) => _attempt(() => _sync.computerVolume(volume: volume));

  Future<void> toggleShuffle() => _attempt(() {
    if (computer case final computer?) _sync.computerShuffle(shuffle: !computer.shuffle);
  });

  /// Off, then the whole queue, then one track.
  Future<void> cycleRepeat() => _attempt(() {
    final repeat = computer?.repeat;
    if (repeat == null) return;
    _sync.computerRepeat(
      repeat: PlayerRepeat.values[(repeat.index + 1) % PlayerRepeat.values.length],
    );
  });

  @override
  void dispose() {
    here.removeListener(_onHere);
    _lifecycle.dispose();
    _sync.setVisible(visible: false);
    unawaited(_updates.cancel());
    unawaited(_notices.close());
    super.dispose();
  }
}
