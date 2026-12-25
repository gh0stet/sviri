import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'library_model.dart';
import 'player.dart';
import 'rust/api/tags.dart';

const _pictures = XTypeGroup(
  label: 'Pictures',
  extensions: ['jpg', 'jpeg', 'png'],
  mimeTypes: ['image/jpeg', 'image/png'],
  uniformTypeIdentifiers: ['public.jpeg', 'public.png'],
);

/// Opens the tag editor for [tracks]. With [lyrics], it starts on the lyrics of the only one.
Future<void> editTags(
  BuildContext context,
  LibraryModel model,
  Player player,
  Int64List tracks, {
  bool lyrics = false,
}) {
  final fullScreen = MediaQuery.sizeOf(context).shortestSide < 600;
  final editor = TagEditor(
    model: model,
    player: player,
    tracks: tracks,
    startOnLyrics: lyrics,
    fullScreen: fullScreen,
  );
  if (fullScreen) {
    return Navigator.push(
      context,
      MaterialPageRoute(fullscreenDialog: true, builder: (_) => editor),
    );
  }
  return showDialog(
    context: context,
    // A stray click must not throw away what was typed.
    barrierDismissible: false,
    builder: (_) => editor,
  );
}

/// A tag in the editor. Only what the user changes is written to the songs.
class _Field {
  _Field(String? value)
    : differs = value == null,
      _before = value ?? '',
      text = TextEditingController(text: value);

  /// The songs have different values, and none of them is shown.
  final bool differs;
  final String _before;
  final TextEditingController text;

  /// Removes the tag from all songs, although the field was empty from the start.
  bool cleared = false;

  bool get changed => cleared || text.text != _before;

  String? get result => changed ? text.text : null;
  int? get number => changed ? int.tryParse(text.text) ?? 0 : null;
}

class TagEditor extends StatefulWidget {
  const TagEditor({
    super.key,
    required this.model,
    required this.player,
    required this.tracks,
    this.startOnLyrics = false,
    this.fullScreen = false,
  });

  final LibraryModel model;
  final Player player;
  final Int64List tracks;
  final bool startOnLyrics;

  /// A page for a phone, and not a dialog.
  final bool fullScreen;

  @override
  State<TagEditor> createState() => _TagEditorState();
}

class _TagEditorState extends State<TagEditor> {
  static String? _number(int? value) => value == null ? null : (value == 0 ? '' : '$value');

  late _Field _title, _artist, _album, _albumArtist, _genre, _year, _trackNo, _discNo, _lyrics;
  List<_Field> _all = const [];

  /// What the songs have now. Null when they differ, empty when there is none.
  Uint8List? _oldCover;

  /// Null when the cover was not changed. Empty to remove it.
  Uint8List? _newCover;

  /// The lyrics on screen elsewhere come from a file next to the song.
  bool _lyricsFromFile = false;

  bool _loaded = false;
  String? _error;

  /// How many songs were handled so far, or null when nothing is being saved.
  int? _saved;
  bool _stop = false;
  List<String> _failed = const [];

  /// Writing to a song was cut short, and it waits for its repair.
  bool _damaged = false;

  bool get _single => widget.tracks.length == 1;
  bool get _saving => _saved != null;
  bool get _changed => _newCover != null || _all.any((field) => field.changed);

  String? get _yearError {
    final text = _year.text.text;
    return _year.changed && text.isNotEmpty && (text.length != 4 || text.startsWith('0'))
        ? 'Four digits'
        : null;
  }

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    for (final field in _all) {
      field.text.dispose();
    }
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final library = widget.model.library;
      final tags = await library.readTags(tracks: widget.tracks);
      if (_single && (tags.lyrics?.isEmpty ?? false)) {
        final lyrics = await library.lyrics(track: widget.tracks.inner.single);
        _lyricsFromFile = lyrics?.fromFile ?? false;
      }
      if (!mounted) return;
      setState(() {
        _all = [
          _title = _Field(tags.title),
          _artist = _Field(tags.artist),
          _album = _Field(tags.album),
          _albumArtist = _Field(tags.albumArtist),
          _genre = _Field(tags.genre),
          _year = _Field(_number(tags.year)),
          _trackNo = _Field(_number(tags.trackNo)),
          _discNo = _Field(_number(tags.discNo)),
          _lyrics = _Field(tags.lyrics),
        ];
        _oldCover = tags.cover;
        _loaded = true;
      });
    } on Object catch (e) {
      if (mounted) setState(() => _error = describeError(e));
    }
  }

  Future<void> _pickCover() async {
    final file = await openFile(acceptedTypeGroups: [_pictures], confirmButtonText: 'Use');
    if (file == null) return;
    final picture = await file.readAsBytes();
    if (mounted && picture.isNotEmpty) setState(() => _newCover = picture);
  }

  Future<void> _save() async {
    setState(() => _saved = 0);
    try {
      if (widget.model.busy) throw 'wait until all songs are read';
      if (!await widget.player.prepareEdits(widget.tracks)) {
        throw 'the app may not change ${_single ? 'this song' : 'these songs'}';
      }
    } on Object catch (e) {
      if (!mounted) return;
      setState(() => _saved = null);
      return notify(context, 'Nothing was saved: ${describeError(e)}');
    }
    if (!mounted) return;
    final changes = TagChanges(
      title: _title.result,
      artist: _artist.result,
      album: _album.result,
      albumArtist: _albumArtist.result,
      genre: _genre.result,
      year: _year.number,
      trackNo: _trackNo.number,
      discNo: _discNo.number,
      lyrics: _lyrics.result,
      cover: _newCover,
    );
    final failed = <String>[];
    for (final (index, track) in widget.tracks.inner.indexed) {
      if (_stop) break;
      setState(() => _saved = index);
      try {
        await widget.player.editTags(track, changes);
      } on Object catch (e) {
        final row = widget.model.library.rows(ids: Int64List.fromList([track])).firstOrNull;
        failed.add('${row?.title ?? 'A song'}: ${describeError(e)}');
      }
      // The window can only be closed by its own buttons, or by closing the app.
      if (!mounted) break;
    }
    try {
      await widget.player.finishEdits(widget.tracks);
      _damaged = (await widget.model.library.interruptedEdits()).isNotEmpty;
    } on Object catch (e) {
      failed.add(describeError(e));
    }
    unawaited(widget.model.reload());
    if (!mounted) return;
    if (failed.isEmpty) {
      Navigator.pop(context);
    } else {
      setState(() {
        _saved = null;
        _failed = failed;
      });
    }
  }

  bool get _finished => _failed.isNotEmpty || _error != null;

  /// Going back is one careless swipe on a phone.
  Future<void> _confirmDiscard() async {
    final discard = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Discard your changes?'),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Keep editing'),
          ),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Discard')),
        ],
      ),
    );
    if ((discard ?? false) && mounted) Navigator.pop(context);
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: !_saving && (!widget.fullScreen || _finished || !_changed),
    onPopInvokedWithResult: (popped, _) {
      if (!popped && !_saving) unawaited(_confirmDiscard());
    },
    child: widget.fullScreen ? _page() : _dialog(),
  );

  Widget _page() => Scaffold(
    appBar: AppBar(
      title: Text(_single ? 'Edit tags' : countSongs(widget.tracks.length)),
      actions: [
        if (!_finished) ...[
          if (_saving && !_single) ...[_progress(), _stopButton()] else _saveButton('Save'),
          const SizedBox(width: 16),
        ],
      ],
    ),
    body: SafeArea(
      child: Column(
        children: [
          if (_saving) const LinearProgressIndicator(),
          Expanded(
            child: Padding(padding: const EdgeInsets.symmetric(horizontal: 16), child: _content()),
          ),
        ],
      ),
    ),
  );

  Widget _dialog() => AlertDialog(
    title: Text(_single ? 'Edit tags' : 'Edit tags of ${countSongs(widget.tracks.length)}'),
    content: SizedBox(width: 680, height: 440, child: _content()),
    actions: _finished
        ? [FilledButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))]
        : [
            if (_saving && !_single) ...[
              _progress(),
              _stopButton(),
            ] else
              TextButton(
                onPressed: _saving ? null : () => Navigator.pop(context),
                child: const Text('Cancel'),
              ),
            _saveButton(_single ? 'Save' : 'Save to ${countSongs(widget.tracks.length)}'),
          ],
  );

  Widget _progress() =>
      Text(_stop ? 'Stopping' : 'Saving ${_saved! + 1} of ${widget.tracks.length}');

  Widget _stopButton() => TextButton(
    onPressed: _stop ? null : () => setState(() => _stop = true),
    child: const Text('Stop'),
  );

  Widget _saveButton(String label) => FilledButton(
    onPressed: _loaded && !_saving && _changed && _yearError == null ? _save : null,
    child: Text(label),
  );

  Widget _content() {
    if (_error case final error?) {
      return Center(
        child: Text('The tags could not be read.\n$error', textAlign: TextAlign.center),
      );
    }
    if (_failed.isNotEmpty) {
      return _Failures(failed: _failed, total: widget.tracks.length, damaged: _damaged);
    }
    if (!_loaded) return const Center(child: CircularProgressIndicator());
    // Keeps the fields from being changed while they are being saved.
    return AbsorbPointer(
      absorbing: _saving,
      child: !_single
          ? _tags()
          : DefaultTabController(
              length: 2,
              initialIndex: widget.startOnLyrics ? 1 : 0,
              child: Column(
                children: [
                  const TabBar(
                    tabs: [
                      Tab(text: 'Tags'),
                      Tab(text: 'Lyrics'),
                    ],
                  ),
                  Expanded(child: TabBarView(children: [_tags(), _lyricsTab()])),
                ],
              ),
            ),
    );
  }

  Widget _tags() => widget.fullScreen
      ? SingleChildScrollView(
          padding: const EdgeInsets.symmetric(vertical: 16),
          child: Column(spacing: 16, children: [_cover(), _inputs()]),
        )
      : Padding(
          padding: const EdgeInsets.only(top: 16),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: 24,
            children: [
              _cover(),
              Expanded(
                child: SingleChildScrollView(
                  padding: const EdgeInsets.only(top: 8),
                  child: _inputs(),
                ),
              ),
            ],
          ),
        );

  Widget _inputs() => Column(
    spacing: 14,
    children: [
      if (_single) _input('Title', _title),
      _input('Artist', _artist, hint: 'Separate several with ;'),
      _input('Album', _album),
      _input('Album artist', _albumArtist),
      _input('Genre', _genre, hint: 'Separate several with ;'),
      Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 12,
        children: [
          Expanded(child: _input('Year', _year, digits: 4, error: _yearError)),
          if (_single) Expanded(child: _input('Track', _trackNo, digits: 4)),
          Expanded(child: _input('Disc', _discNo, digits: 3)),
        ],
      ),
    ],
  );

  Widget _input(String label, _Field field, {String? hint, int? digits, String? error}) {
    final untouched = field.differs && !field.changed;
    return TextField(
      controller: field.text,
      onChanged: (_) => setState(() => field.cleared = false),
      inputFormatters: digits == null
          ? null
          : [FilteringTextInputFormatter.digitsOnly, LengthLimitingTextInputFormatter(digits)],
      decoration: InputDecoration(
        labelText: label,
        errorText: error,
        isDense: true,
        border: const OutlineInputBorder(),
        floatingLabelBehavior: field.differs ? FloatingLabelBehavior.always : null,
        hintText: untouched
            ? 'Different values'
            : field.cleared
            ? 'Will be removed'
            : hint,
        suffixIcon: untouched
            ? IconButton(
                tooltip: 'Remove it from all songs',
                iconSize: 18,
                icon: const Icon(Icons.close),
                onPressed: () => setState(() => field.cleared = true),
              )
            : null,
      ),
    );
  }

  Widget _cover() {
    final wide = widget.fullScreen;
    final size = wide ? 132.0 : 200.0;
    final colors = Theme.of(context).colorScheme;
    final cover = _newCover ?? _oldCover;
    Widget empty(String text) => ColoredBox(
      color: colors.surfaceContainerHighest,
      child: Center(child: Text(text, textAlign: TextAlign.center)),
    );
    final picture = ClipRRect(
      borderRadius: BorderRadius.circular(wide ? 14 : 0),
      child: SizedBox.square(
        dimension: size,
        child: cover == null
            ? empty('Different covers')
            : cover.isEmpty
            ? empty('No cover')
            : Image.memory(
                cover,
                fit: BoxFit.contain,
                gaplessPlayback: true,
                errorBuilder: (_, _, _) => empty('This is not a picture that can be shown'),
              ),
      ),
    );
    final buttons = [
      TextButton(onPressed: _pickCover, child: const Text('Choose a picture')),
      if (cover == null || cover.isNotEmpty)
        TextButton(
          onPressed: () => setState(() => _newCover = Uint8List(0)),
          child: const Text('Remove'),
        ),
      if (_newCover != null)
        TextButton(onPressed: () => setState(() => _newCover = null), child: const Text('Undo')),
    ];
    return wide
        ? Row(
            spacing: 10,
            children: [
              picture,
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: buttons),
              ),
            ],
          )
        : Column(children: [picture, const SizedBox(height: 8), ...buttons]);
  }

  Widget _lyricsTab() => Padding(
    padding: const EdgeInsets.only(top: 16),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 8,
      children: [
        Expanded(
          child: TextField(
            controller: _lyrics.text,
            onChanged: (_) => setState(() {}),
            expands: true,
            maxLines: null,
            textAlignVertical: TextAlignVertical.top,
            decoration: const InputDecoration(border: OutlineInputBorder()),
          ),
        ),
        Text(
          _lyricsFromFile
              ? 'This song gets its lyrics from the .lrc file next to it, which is not changed '
                    'here. What you write here is saved in the song itself.'
              : 'Plain text, or lines that start with a time such as [01:23.45] to follow the song.',
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ],
    ),
  );
}

class _Failures extends StatelessWidget {
  const _Failures({required this.failed, required this.total, required this.damaged});

  final List<String> failed;
  final int total;
  final bool damaged;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    spacing: 12,
    children: [
      Text(
        [
          total == 1
              ? 'The song could not be saved.'
              : '${failed.length} of ${countSongs(total)} could not be saved.',
          if (damaged)
            'Restart the app to repair what was only partly written.'
          else
            total == 1 ? 'It was left as it was.' : 'They were left as they were.',
        ].join(' '),
      ),
      Expanded(
        child: SelectionArea(child: ListView(children: [for (final line in failed) Text(line)])),
      ),
    ],
  );
}
