import 'dart:async';
import 'dart:math';

import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'android_player.dart';
import 'library_model.dart';
import 'phone_link.dart';
import 'phone/recents.dart';
import 'player.dart';
import 'rust/api/player.dart' show Levelling, MixFilter, PlayerRepeat;
import 'rust/api/library.dart' show TrackPlace, TrackRow;
import 'rust/api/playlists.dart' show Playlist;
import 'rust/api/sync.dart';
import 'rust/api/tags.dart';
import 'settings.dart';

/// Why the music of the computer cannot go on here: this phone does not have the song.
class OnlyThere {
  const OnlyThere({required this.title, required this.track, required this.rest, this.start});

  final String title;

  /// Null if this phone does not know the song, and so cannot download it either.
  final int? track;

  /// The songs behind it in the list, as far as this phone knows them.
  final ({Int64List here, Int64List missing}) rest;

  /// Plays it on the computer after all. Null if it plays there already.
  final Future<void> Function()? start;
}

/// What the phone app shows and controls: the player on the computer while the phone is its
/// remote, and the phone's own player otherwise.
class PhonePlayer extends Player {
  PhonePlayer(this.here, this._sync, this._link, Settings settings)
    : playlistPlays = PlaylistPlays(settings) {
    here.addListener(_onHere);
    _link.addListener(_checkAwaited);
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

  final _questions = StreamController<OnlyThere>.broadcast();

  /// Asks the user what to do about a song that was tapped but cannot play on this phone.
  Stream<OnlyThere> get questions => _questions.stream;

  /// The song that moves here from the computer as soon as it is downloaded.
  int? _awaited;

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

  /// What comes next on the computer. Null if this does not control it, or if Sviri there is too old to
  /// say.
  ComputerQueue? get computerQueue {
    final version = _state?.queueVersion ?? 0;
    if (computer == null || version == 0) return null;
    if (version != _queueVersion) {
      _queueVersion = version;
      _queue = _sync.computerQueue();
    }
    return _queue;
  }

  ComputerQueue? _queue;
  int _queueVersion = 0;

  /// What the computer plays and what comes after it, as far as this phone knows the songs.
  Int64List get _computerSongs => Int64List.fromList([
    ?computer?.song?.trackId,
    for (final item in computerQueue?.items ?? const <ComputerQueueItem>[]) ?item.trackId,
  ]);

  Future<void> jumpOnComputer(int item) => _changeQueue(() => _sync.computerJumpTo(item: item));
  Future<void> removeOnComputer(int item) => _changeQueue(() => _sync.computerRemove(item: item));

  /// Puts an item behind the one that is [after], or first if that is null.
  Future<void> moveOnComputer(int item, {int? after}) =>
      _changeQueue(() => _sync.computerMove(item: item, after: after));

  /// Shows the effect right away. The next update comes a moment later, and a song that was just dropped
  /// would jump back until then.
  Future<void> _changeQueue(void Function() change) => _attempt(() {
    change();
    _queue = _sync.computerQueue();
    notifyListeners();
  });
  Future<void> setComputerMix(MixFilter filter) =>
      _attempt(() => _sync.computerMixFilter(filter: filter));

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

  final PlaylistPlays playlistPlays;

  /// The playlist that was last played from here, with its name, and the song of it that was noticed.
  ({int id, String name, int? song})? _playlist;

  /// Remembers for each song that it came from the playlist, so that one that plays for hours stays
  /// ahead of its own songs.
  void _notePlaylist() {
    final playlist = _playlist;
    if (playlist == null || trackId == null || trackId == playlist.song) return;
    // Something else was started, maybe on the computer.
    if (source != playlist.name) return;
    _playlist = (id: playlist.id, name: playlist.name, song: trackId);
    playlistPlays.played(playlist.id);
  }

  void _onHere() {
    _notePlaylist();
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
    _notePlaylist();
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
    _from(model.playlist);
    await _play(model.ids, index, model.playlist?.name ?? 'Library');
  });

  Future<void> _play(Int64List ids, int index, String source) async {
    final onlyThere = _link.isElsewhere(ids.inner[index]);
    final connected = computerLink == ComputerLink.connected;
    if (connected && computerPicked) return _startOnComputer(ids, index, source: source);
    if (connected && onlyThere) {
      final song = ids.inner[index];
      return _questions.add(
        OnlyThere(
          title:
              here.library.rows(ids: Int64List.fromList([song])).firstOrNull?.title ?? 'This song',
          track: song,
          rest: await _behind(ids, index),
          start: () => _attempt(() => _startOnComputer(ids, index, source: source)),
        ),
      );
    }
    if (!onlyThere) return here.playSongs(ids, index, source: source);
    _tell(
      computerLink == ComputerLink.tooOld
          ? 'This song is only on $computerName. Update Sviri there to play it from here.'
          : 'This song is only on $computerName, which cannot be reached now.',
    );
  }

  /// Plays [ids] from [index] on. [source] is where they are from, such as the name of an album.
  /// With [all], a first song that is out of reach is skipped.
  Future<void> playSongs(
    Int64List ids,
    int index, {
    required String source,
    bool all = false,
    Playlist? playlist,
  }) => _attempt(() async {
    _from(playlist);
    if (all && !playsOnComputer && await _someHere(ids)) {
      return here.playSongs(ids, index, source: source);
    }
    await _play(ids, index, source);
  });

  void _from(Playlist? playlist) =>
      _playlist = playlist == null ? null : (id: playlist.id, name: playlist.name, song: null);

  /// Plays all of [ids] in random order.
  Future<void> shuffleSongs(Int64List ids, {required String source, Playlist? playlist}) =>
      _attempt(() async {
        _from(playlist);
        if (!playsOnComputer && await _someHere(ids)) {
          return here.playSongs(ids, Random().nextInt(ids.length), source: source, shuffled: true);
        }
        await _play(Int64List.fromList([...ids.inner]..shuffle()), 0, source);
      });

  /// Plays a song, and then others like it.
  Future<void> startMix(TrackRow song) => _attempt(() async {
    _from(null);
    if (playsOnComputer) {
      final ids = Int64List.fromList([song.id]);
      return _startOnComputer(ids, 0, source: song.title, mix: true);
    }
    final mix = await here.library.mix(track: song.id, count: _mixLength);
    if (mix.isEmpty) {
      return _tell(
        song.place == TrackPlace.computer || song.place == TrackPlace.waiting
            ? 'This song is only on $computerName, which cannot be reached now.'
            : 'There are no other songs on this phone to mix it with.',
      );
    }
    await here.playSongs(mix, 0, source: 'Mix from ${song.title}');
  });

  /// About three hours.
  static const _mixLength = 50;

  Future<bool> _someHere(Int64List ids) async =>
      (await here.library.playableOffline(ids: ids)).isNotEmpty;

  Future<void> _startOnComputer(
    Int64List ids,
    int index, {
    required String source,
    bool mix = false,
    int? movedAtMs,
  }) async {
    _awaited = null;
    await _sync.startOnComputer(
      ids: ids,
      index: index,
      movedAtMs: movedAtMs,
      source: source,
      mix: mix,
    );
    if (here.playing) await here.pause();
  }

  /// Makes the computer the place where music plays. What this phone plays goes on there.
  Future<void> pickComputer() => _attempt(() async {
    if (here.playing && computerLink == ComputerLink.connected) {
      final queue = await here.queue();
      if (queue != null) {
        return _startOnComputer(
          queue.ids,
          queue.index,
          movedAtMs: queue.positionMs,
          source: here.source,
        );
      }
    }
    _awaited = null;
    _sync.pickComputer(computer: true);
  });

  /// Makes this phone the place where music plays. What the computer plays goes on here, at the same
  /// position. If this phone does not have the song, nothing changes, and the answer says so.
  Future<OnlyThere?> pickHere() async {
    final playing = computer;
    if (playing == null) {
      _sync.pickComputer(computer: false);
      return null;
    }
    final track = playing.song!.trackId;
    if (track != null && await _isHere(track)) {
      await _attempt(_moveHere);
      return null;
    }
    final rest = await _behind(_computerSongs, track == null ? -1 : 0);
    return OnlyThere(title: playing.song!.title, track: track, rest: rest);
  }

  Future<bool> _isHere(int track) async =>
      (await here.library.playableOffline(ids: Int64List.fromList([track]))).isNotEmpty;

  Future<void> _moveHere() async {
    final playing = computer;
    if (playing == null) return;
    await here.playSongs(
      _computerSongs,
      0,
      source: source,
      movedAt: (positionMs: position.inMilliseconds, playing: playing.playing),
    );
    if (playing.playing) _sync.computerToggle();
    _sync.pickComputer(computer: false);
  }

  /// Which songs behind the one at [index] are on this phone.
  Future<({Int64List here, Int64List missing})> _behind(Int64List list, int index) async {
    final rest = Int64List.fromList([...list.inner.skip(index + 1)]);
    final here = await this.here.library.playableOffline(ids: rest);
    final known = here.inner.toSet();
    return (
      here: here,
      missing: Int64List.fromList([
        for (final id in rest.inner)
          if (!known.contains(id)) id,
      ]),
    );
  }

  /// Downloads the song, and [more] after it, and moves the music here once the song is there. Until
  /// then the computer plays on.
  Future<void> downloadThenPlayHere(OnlyThere song, {Int64List? more}) => _attempt(() async {
    _awaited = song.track;
    _fromTap = song.start != null;
    await _link.download(Int64List.fromList([song.track!, ...?more?.inner]));
    notifyListeners();
    _tell('Downloading ${song.title}. It plays here as soon as it is on this phone.');
    await _checkAwaited();
  });

  /// The awaited song was tapped, and does not play on the computer.
  bool _fromTap = false;

  Future<void> _checkAwaited() async {
    final track = _awaited;
    if (track == null || !await _isHere(track) || _awaited != track) return;
    _awaited = null;
    if (_fromTap) return _attempt(() => here.playSongs(Int64List.fromList([track]), 0));
    if (computer?.song!.trackId == track) return _attempt(_moveHere);
    // It took longer than the song.
    _tell('The song is on this phone now. $computerName already plays the next one.');
  }

  /// Plays what this phone has, and pauses the computer.
  Future<void> playHereInstead(Int64List ids) => _attempt(() async {
    if (computer?.playing ?? false) _sync.computerToggle();
    _sync.pickComputer(computer: false);
    await here.playSongs(ids, 0);
  });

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
  String get source => computer == null
      ? here.source
      : switch (computerQueue) {
          ComputerQueue(mix: true, :final source) => 'Mix from $source',
          final queue => queue?.source ?? '',
        };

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
    _link.removeListener(_checkAwaited);
    unawaited(_questions.close());
    _lifecycle.dispose();
    _sync.setVisible(visible: false);
    unawaited(_updates.cancel());
    unawaited(_notices.close());
    super.dispose();
  }
}
