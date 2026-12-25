import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../rust/api/info.dart';
import '../rust/api/library.dart';
import 'song_info.dart';

/// Shows what was found online, song by song, and writes into the songs what the user agrees to.
class SongInfoDialog extends StatefulWidget {
  const SongInfoDialog({super.key, required this.finder, this.tracks});

  final SongInfoFinder finder;

  /// Songs to look up as soon as the user has agreed to that.
  final Int64List? tracks;

  static Future<void> show(BuildContext context, SongInfoFinder finder, {Int64List? tracks}) =>
      showDialog<void>(
        context: context,
        builder: (_) => SongInfoDialog(finder: finder, tracks: tracks),
      );

  @override
  State<SongInfoDialog> createState() => _SongInfoDialogState();
}

class _SongInfoDialogState extends State<SongInfoDialog> {
  SongInfoFinder get finder => widget.finder;

  /// Whether what was written is on screen, and not what was found.
  bool _showFilled = false;

  /// The user's choice, where it is not the one that was made for them: only sure finds are ticked.
  final _ticked = <int, bool>{};

  List<String> _failed = const [];

  /// Before the first look into the library, nothing found means nothing.
  bool _loaded = false;

  bool _isTicked(SongInfo info) => _ticked[info.track] ?? info.sure;

  @override
  void initState() {
    super.initState();
    _begin();
  }

  Future<void> _begin() async {
    if (widget.tracks case final tracks?) finder.lookUp(tracks);
    await finder.read();
    if (mounted) setState(() => _loaded = true);
  }

  Future<void> _write(Future<List<String>> Function(List<int>) action, List<int> tracks) async {
    setState(() => _failed = const []);
    final failed = await action(tracks);
    if (mounted) setState(() => _failed = failed);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: finder,
    builder: (context, _) => finder.on ? _results() : _consent(),
  );

  Widget _consent() => AlertDialog(
    title: const Text('Find missing info online?'),
    content: SizedBox(
      width: 560,
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 14,
          children: [
            const Text(
              'Sviri can look for missing titles, artists, albums, years, track numbers and covers '
              'in MusicBrainz and the Cover Art Archive, two free databases.',
            ),
            const Text(
              'For that, it sends them the title, artist, album and length of a song, or what '
              'the names of its file and folders say. Like every website, they also see your internet '
              'address. The songs themselves never leave this computer.',
            ),
            const Text(
              'You see everything before it is written into a song, nothing that is already there '
              'gets replaced, and you can undo it. Covers belong to the artists and labels, so keep '
              'them for yourself.',
            ),
            _LyricsTile(finder: finder),
          ],
        ),
      ),
    ),
    actions: [
      TextButton(onPressed: () => Navigator.pop(context), child: const Text('Not now')),
      FilledButton(
        onPressed: () {
          finder.setOn(true);
          _begin();
        },
        child: const Text('Turn on'),
      ),
    ],
  );

  Widget _results() {
    final list = _showFilled ? finder.filled : finder.found;
    final chosen = [
      for (final info in finder.found)
        if (_isTicked(info)) info.track,
    ];
    final writing = finder.writing;
    return AlertDialog(
      title: Row(
        children: [
          const Expanded(child: Text('Missing info')),
          SegmentedButton<bool>(
            showSelectedIcon: false,
            segments: [
              ButtonSegment(value: false, label: Text('Found ${finder.found.length}')),
              ButtonSegment(value: true, label: Text('Filled in ${finder.filled.length}')),
            ],
            selected: {_showFilled},
            onSelectionChanged: (value) => setState(() => _showFilled = value.single),
          ),
        ],
      ),
      content: SizedBox(
        width: 780,
        height: 480,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _Search(finder: finder),
            if (_failed.isNotEmpty) _Failures(failed: _failed),
            Expanded(
              child: list.isEmpty
                  ? Center(child: Text(_emptyText(), textAlign: TextAlign.center))
                  : ListView.builder(
                      itemCount: list.length,
                      itemBuilder: (context, index) => _tile(list[index]),
                    ),
            ),
            const SizedBox(height: 8),
            Text(
              'Song info from MusicBrainz, covers from the Cover Art Archive'
              '${finder.lyrics ? ', lyrics from LRCLIB' : ''}.',
              style: Theme.of(context).textTheme.bodySmall!
                  .copyWith(color: Theme.of(context).colorScheme.onSurfaceVariant),
            ),
          ],
        ),
      ),
      actions: [
        if (writing case (final done, final total)) ...[
          Text('Song ${done + 1} of $total'),
          TextButton(onPressed: finder.stopWriting, child: const Text('Stop')),
        ] else ...[
          if (_showFilled && finder.filled.isNotEmpty)
            TextButton(
              onPressed: () => _write(finder.undo, [for (final info in finder.filled) info.track]),
              child: const Text('Undo all'),
            ),
          TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close')),
          if (!_showFilled)
            FilledButton(
              onPressed: chosen.isEmpty ? null : () => _write(finder.fill, chosen),
              child: Text(chosen.isEmpty ? 'Fill in' : 'Fill in ${countSongs(chosen.length)}'),
            ),
        ],
      ],
    );
  }

  String _emptyText() {
    if (!_loaded || finder.searching) return '';
    if (_showFilled) return 'Nothing was filled in yet.';
    if (finder.progress.total > 0) {
      return 'Nothing was found.\n'
          'Songs with an artist and a title in their tags or file name have the best chances.';
    }
    return 'Nothing is waiting here.\n'
        'Select songs in a list and choose "Find missing info", or let Sviri go through the whole '
        'library in the settings.';
  }

  Widget _tile(SongInfo info) {
    final song = finder.model.library.rows(ids: Int64List.fromList([info.track])).firstOrNull;
    if (song == null) return const SizedBox.shrink();
    final busy = finder.writing != null;
    return _InfoTile(
      song: song,
      info: info,
      ticked: _showFilled ? null : _isTicked(info),
      onTick: busy ? null : (value) => setState(() => _ticked[info.track] = value),
      action: _showFilled
          ? TextButton(
              onPressed: busy ? null : () => _write(finder.undo, [info.track]),
              child: const Text('Undo'),
            )
          : IconButton(
              tooltip: 'This is wrong, forget it',
              icon: const Icon(Icons.close, size: 20),
              onPressed: busy ? null : () => finder.dismiss([info.track]),
            ),
    );
  }
}

/// How far the search is, and what keeps it from going on.
class _Search extends StatelessWidget {
  const _Search({required this.finder});

  final SongInfoFinder finder;

  @override
  Widget build(BuildContext context) {
    final progress = finder.progress;
    if (progress.trouble case final trouble?) {
      return Padding(
        padding: const EdgeInsets.only(bottom: 12),
        child: Text(
          'The search has stopped: $trouble. Try again later.',
          style: TextStyle(color: Theme.of(context).colorScheme.error),
        ),
      );
    }
    if (!finder.searching) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Row(
        spacing: 16,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 6,
              children: [
                Text(
                  'Looking up ${progress.done + 1} of ${countSongs(progress.total)}. '
                  'This takes a few seconds for each.',
                ),
                LinearProgressIndicator(value: progress.done / progress.total),
              ],
            ),
          ),
          TextButton(onPressed: finder.stop, child: const Text('Stop')),
        ],
      ),
    );
  }
}

class _Failures extends StatelessWidget {
  const _Failures({required this.failed});

  final List<String> failed;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 12),
    child: ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: 96),
      child: SingleChildScrollView(
        child: SelectableText(
          'These were left as they were:\n${failed.join('\n')}',
          style: TextStyle(color: Theme.of(context).colorScheme.error),
        ),
      ),
    ),
  );
}

class _InfoTile extends StatelessWidget {
  const _InfoTile({
    required this.song,
    required this.info,
    required this.ticked,
    required this.onTick,
    required this.action,
  });

  final TrackRow song;
  final SongInfo info;

  /// Null where there is nothing to choose.
  final bool? ticked;
  final ValueChanged<bool>? onTick;
  final Widget action;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodyMedium!.copyWith(color: theme.colorScheme.onSurfaceVariant);
    final now = [song.title, if (song.artist.isNotEmpty) song.artist].join(' · ');
    final onTick = this.onTick;
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: ticked == null || onTick == null ? null : () => onTick(!ticked!),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 4),
        child: Row(
          spacing: 12,
          children: [
            if (ticked case final ticked?)
              Checkbox(
                value: ticked,
                onChanged: onTick == null ? null : (value) => onTick(value ?? false),
              ),
            Cover(path: info.cover ?? song.cover, size: 48),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: 2,
                children: [
                  Text(now, maxLines: 1, overflow: TextOverflow.ellipsis),
                  Text.rich(
                    TextSpan(children: _added(theme.colorScheme.onSurface)),
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: muted,
                  ),
                ],
              ),
            ),
            if (!info.sure && ticked != null)
              Tooltip(
                message: 'The name or the length does not fit exactly. Tick it if it is this song.',
                child: Row(
                  spacing: 4,
                  children: [
                    Icon(Icons.help_outline, size: 18, color: theme.colorScheme.primary),
                    const Text('Is this right?'),
                  ],
                ),
              ),
            action,
          ],
        ),
      ),
    );
  }

  /// "Title Клетва, artist Сигнал, cover": the names muted, what is new not.
  List<InlineSpan> _added(Color color) {
    final parts = [
      if (info.title case final title?) ('Title ', title),
      if (info.artist case final artist?) ('Artist ', artist),
      if (info.album case final album?) ('Album ', album),
      if (info.year case final year?) ('Year ', '$year'),
      if (info.trackNo case final number?) ('Track ', '$number'),
      if (info.hasCover) ('', 'Cover'),
      if (info.hasLyrics) ('', info.syncedLyrics ? 'Synced lyrics' : 'Lyrics'),
    ];
    return [
      for (final (index, (name, value)) in parts.indexed) ...[
        if (index > 0) const TextSpan(text: '  ·  '),
        TextSpan(text: name),
        TextSpan(
          text: value,
          style: TextStyle(color: color),
        ),
      ],
    ];
  }
}

/// Lyrics are asked for separately, because nobody vouches for the right to share them.
class _LyricsTile extends StatelessWidget {
  const _LyricsTile({required this.finder});

  final SongInfoFinder finder;

  @override
  Widget build(BuildContext context) => CheckboxListTile(
    contentPadding: EdgeInsets.zero,
    controlAffinity: ListTileControlAffinity.leading,
    title: const Text('Lyrics too, from LRCLIB'),
    subtitle: const Text(lyricsNote),
    value: finder.lyrics,
    onChanged: (value) => finder.setLyrics(value ?? false),
  );
}

const lyricsNote =
    'Volunteers collect them there. Most lyrics are under copyright, and LRCLIB does not say that it '
    'has a license for them. Whether you may save them depends on where you live.';
