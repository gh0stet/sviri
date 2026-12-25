import 'dart:async';

import 'package:collection/collection.dart';
import 'package:flutter/rendering.dart' show ScrollDirection;
import 'package:material_ui/material_ui.dart';

import 'library_model.dart';
import 'player.dart';
import 'rust/api/tags.dart';

/// The lyrics of the current track. If they are synced, they follow the song, and a tap on a
/// line plays from there.
class LyricsView extends StatefulWidget {
  const LyricsView({super.key, required this.model, required this.player, this.large = false});

  final LibraryModel model;
  final Player player;

  /// For a whole page on a phone.
  final bool large;

  @override
  State<LyricsView> createState() => _LyricsViewState();
}

class _LyricsViewState extends State<LyricsView> {
  /// How long the lyrics stay where the user has scrolled to.
  static const _handsOff = Duration(seconds: 4);

  final _scroll = ScrollController();
  final _currentKey = GlobalKey();
  final _sinceScrolled = Stopwatch();
  late final AppLifecycleListener _lifecycle;
  Timer? _timer;

  int? _track;
  int _trackChanges = 0;
  SongLyrics? _lyrics;
  String? _error;
  bool _loaded = false;

  /// The line that is being sung, or -1 before the first one.
  int _line = -1;

  Player get player => widget.player;
  bool get _synced => _lyrics?.timesMs.isNotEmpty ?? false;

  @override
  void initState() {
    super.initState();
    player.addListener(_onPlayer);
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _onPlayer());
    _onPlayer();
  }

  @override
  void dispose() {
    player.removeListener(_onPlayer);
    _lifecycle.dispose();
    _timer?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  void _onPlayer() {
    // Edited tags can hold new lyrics.
    if (player.trackId != _track || player.trackChanges != _trackChanges) {
      unawaited(_load());
    }
    _follow();
    final state = WidgetsBinding.instance.lifecycleState;
    final visible = state == null || state == .resumed || state == .inactive;
    // Also while paused, because the position can still be moved.
    if (_synced && visible) {
      _timer ??= Timer.periodic(const Duration(milliseconds: 100), (_) => _follow());
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }

  Future<void> _load() async {
    final track = player.trackId;
    final sameTrack = track == _track;
    final changes = player.trackChanges;
    _track = track;
    _trackChanges = changes;
    if (!sameTrack) {
      setState(() {
        _lyrics = null;
        _loaded = false;
        _line = -1;
      });
    }
    SongLyrics? lyrics;
    String? error;
    try {
      if (track != null) {
        lyrics = await widget.model.library.lyrics(track: track);
      }
    } on Object catch (e) {
      error = describeError(e);
    }
    if (!mounted || track != _track || changes != _trackChanges) return;
    setState(() {
      _lyrics = lyrics;
      _error = error;
      _loaded = true;
      _line = -1;
    });
    if (!sameTrack && _scroll.hasClients) _scroll.jumpTo(0);
    _onPlayer();
  }

  /// Moves on to the line for the current position.
  void _follow() {
    final times = _lyrics?.timesMs.inner;
    if (times == null || times.isEmpty) return;
    // The last line that has started.
    final line = lowerBound(times, player.position.inMilliseconds + 1) - 1;
    if (line == _line) return;
    setState(() => _line = line);
    if (_sinceScrolled.isRunning && _sinceScrolled.elapsed < _handsOff) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final current = _currentKey.currentContext;
      if (current == null || !current.mounted) return;
      Scrollable.ensureVisible(
        current,
        alignment: 0.4,
        duration: const Duration(milliseconds: 250),
        curve: Curves.easeOut,
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final lyrics = _lyrics;
    if (_track == null) return const Center(child: Text('Nothing is playing'));
    if (!_loaded) {
      // Lyrics on this device are there at once. The computer can take seconds to answer.
      return widget.model.isElsewhere(_track!)
          ? const Center(child: CircularProgressIndicator())
          : const SizedBox.shrink();
    }
    if (lyrics == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(_error ?? 'This song has no lyrics', textAlign: TextAlign.center),
              if (_error != null)
                TextButton(onPressed: () => unawaited(_load()), child: const Text('Try again')),
            ],
          ),
        ),
      );
    }
    return NotificationListener<UserScrollNotification>(
      onNotification: (scroll) {
        if (scroll.direction != ScrollDirection.idle) {
          _sinceScrolled
            ..reset()
            ..start();
        }
        return false;
      },
      child: SingleChildScrollView(
        controller: _scroll,
        // Lets the last lines reach the middle too.
        padding: EdgeInsets.fromLTRB(8, 8, 8, _synced ? 240 : 16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (index, line) in lyrics.lines.indexed)
              _lineWidget(theme, lyrics, index, line),
          ],
        ),
      ),
    );
  }

  Widget _lineWidget(ThemeData theme, SongLyrics lyrics, int index, String line) {
    final style = widget.large
        ? theme.textTheme.bodyLarge!.copyWith(fontSize: 22, height: 1.3)
        : theme.textTheme.bodyLarge!;
    final gap = widget.large ? 11.0 : 6.0;
    if (!_synced) {
      return Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
        child: Text(line, style: style),
      );
    }
    final current = index == _line;
    return InkWell(
      key: current ? _currentKey : null,
      canRequestFocus: false,
      borderRadius: BorderRadius.circular(6),
      onTap: () {
        _sinceScrolled
          ..stop()
          ..reset();
        player.seek(Duration(milliseconds: lyrics.timesMs.inner[index]));
      },
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: 8, vertical: gap),
        child: Text(
          // An empty line marks a pause in the singing.
          line.isEmpty ? '♪' : line,
          style: style.copyWith(
            color: current ? theme.colorScheme.primary : theme.colorScheme.onSurfaceVariant,
            // Only the color changes. Bold text could wrap differently and move the lines below.
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
  }
}
