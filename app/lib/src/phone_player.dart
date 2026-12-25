import 'dart:async';
import 'dart:math';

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
    await _play(model.ids, index, model.playlist?.name ?? 'Library');
  });

  Future<void> _play(Int64List ids, int index, String source) async {
    final onlyThere = _link.isElsewhere(ids.inner[index]);
    final connected = computerLink == ComputerLink.connected;
    if (connected && (onlyThere || computerPicked)) return _startOnComputer(ids, index);
    if (!onlyThere) return here.playSongs(ids, index, source: source);
    _tell(
      computerLink == ComputerLink.tooOld
          ? 'This song is only on $computerName. Update Sviri there to play it from here.'
          : 'This song is only on $computerName, which cannot be reached now.',
    );
  }

  /// Plays [ids] from [index] on. [source] is where they are from, such as the name of an album.
  /// With [all], a first song that is out of reach is skipped.
  Future<void> playSongs(Int64List ids, int index, {required String source, bool all = false}) =>
      _attempt(() async {
        if (all && !playsOnComputer && await _someHere(ids)) {
          return here.playSongs(ids, index, source: source);
        }
        await _play(ids, index, source);
      });

  /// Plays all of [ids] in random order.
  Future<void> shuffleSongs(Int64List ids, {required String source}) => _attempt(() async {
    if (!playsOnComputer && await _someHere(ids)) {
      return here.playSongs(ids, Random().nextInt(ids.length), source: source, shuffled: true);
    }
    await _play(Int64List.fromList([...ids.inner]..shuffle()), 0, source);
  });

  Future<bool> _someHere(Int64List ids) async =>
      (await here.library.playableOffline(ids: ids)).isNotEmpty;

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

  /// Behind the current song, or at the end of what is up next. Returns whether it worked.
  Future<bool> addToQueue(Int64List ids, {required bool next}) async {
    var worked = false;
    await _attempt(() async {
      if (playsOnComputer) {
        await (next ? _sync.playNextOnComputer(ids: ids) : _sync.enqueueOnComputer(ids: ids));
      } else if (await _someHere(ids)) {
        await here.addToQueue(ids, next: next);
      } else {
        return _tell(
          '${ids.length == 1 ? 'This song is' : 'These songs are'} only on $computerName, '
          'which cannot be reached now.',
        );
      }
      worked = true;
    });
    return worked;
  }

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

  /// What the queue was started from. Empty if that is not known.
  String get source => computer == null ? here.source : '';

  /// Of the device that plays, 0 to 100.
  double get volume => switch (computer) {
    null => here.volume,
    final computer => computer.muted ? 0 : computer.volume,
  };
  Future<void> setVolume(double volume) => _attempt(
    () => computer == null ? here.setVolume(volume) : _sync.computerVolume(volume: volume),
  );

  bool get shuffle => computer?.shuffle ?? here.shuffle;
  Future<void> toggleShuffle() => _attempt(
    () => computer == null
        ? here.toggleShuffle()
        : _sync.computerShuffle(shuffle: !computer!.shuffle),
  );

  PlayerRepeat get repeat => computer?.repeat ?? here.repeat;

  /// Off, then the whole queue, then one track.
  Future<void> cycleRepeat() => _attempt(() {
    final next = PlayerRepeat.values[(repeat.index + 1) % PlayerRepeat.values.length];
    return computer == null ? here.setRepeat(next) : _sync.computerRepeat(repeat: next);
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
