import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'format.dart';
import 'phone_link.dart';
import 'phone_player.dart';
import 'platform.dart';
import 'player_bar.dart';
import 'rust/api/sync.dart';

/// The user's computer: what plays there, and copying songs between it and this phone.
class SyncPage extends StatefulWidget {
  const SyncPage({super.key, required this.link, required this.player, this.code});

  final PhoneLink link;
  final PhonePlayer player;

  /// Pair with this code right away.
  final String? code;

  @override
  State<SyncPage> createState() => _SyncPageState();
}

class _SyncPageState extends State<SyncPage> {
  bool _pairing = false;

  /// Why pairing did not work. Stays on screen, because it says what to do.
  String? _pairingProblem;

  PhoneLink get link => widget.link;

  @override
  void initState() {
    super.initState();
    if (widget.code case final code?) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _pair(() async => code));
    }
  }

  /// Pairs with the code that [read] returns. Null means that the user went back.
  Future<void> _pair(Future<String?> Function() read) async {
    setState(() => _pairingProblem = null);
    try {
      final code = await read();
      if (code == null || !mounted) return;
      setState(() => _pairing = true);
      final problem = await link.pair(code);
      if (mounted) setState(() => _pairingProblem = _pairingText(problem));
    } on Object catch (e) {
      if (mounted) setState(() => _pairingProblem = errorText(e));
    } finally {
      if (mounted) setState(() => _pairing = false);
    }
  }

  static String? _pairingText(SyncProblem? problem) => switch (problem?.kind) {
    null => null,
    ProblemKind.unreachable =>
      'Your computer did not answer. Check that both devices are on the same Wi-Fi, and that '
          'the firewall on your computer allows Music on private networks.',
    ProblemKind.codeRefused => 'This code was already used or is too old. Scan the new one.',
    _ => 'Could not connect: ${problem!.text}',
  };

  Future<void> _confirm(String question, String action, Future<void> Function() run) async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        content: Text(question),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context), child: const Text('Back')),
          TextButton(onPressed: () => Navigator.pop(context, true), child: Text(action)),
        ],
      ),
    );
    if (yes == true && mounted) await orShowError(context, run);
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('My computer')),
    body: ListenableBuilder(
      listenable: link,
      builder: (context, _) {
        final state = link.state;
        if (state == null) return const SizedBox.shrink();
        final computer = state.computer;
        final lostPairing = state.syncProblem?.kind == ProblemKind.notPaired;
        return ListView(
          children: [
            if (_pairing) const LinearProgressIndicator(),
            if (computer == null || lostPairing) ..._connect(lostPairing ? computer : null),
            if (computer != null) ...[
              ListTile(
                leading: const Icon(Icons.computer),
                title: Text(computer),
                subtitle: Text(_syncText(state)),
                trailing: IconButton(
                  tooltip: 'Sync now',
                  icon: const Icon(Icons.sync),
                  onPressed: state.syncing ? null : link.syncNow,
                ),
              ),
              if (state.comparing case final comparing?)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16),
                  child: LinearProgressIndicator(value: comparing),
                ),
              if (!lostPairing) ...[
                OutputChoice(player: widget.player),
                _Playing(player: widget.player),
              ],
              const Divider(),
            ],
            if (computer != null || state.downloaded > 0) ...[
              const _Heading('Copy songs to this phone'),
              ..._downloads(state),
            ],
            if (computer != null) ...[
              const _Heading('Copy songs to the computer'),
              ..._uploads(state),
            ],
            if (computer != null) ...[
              const Divider(),
              ListTile(
                leading: const Icon(Icons.link_off),
                title: const Text('Disconnect from this computer'),
                onTap: () => _confirm(
                  'Songs you have downloaded stay on this phone. The others disappear from it.',
                  'Disconnect',
                  link.unpair,
                ),
              ),
            ],
          ],
        );
      },
    ),
  );

  List<Widget> _connect(String? lost) => [
    Padding(
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
      child: Text(
        lost != null
            ? '$lost no longer accepts this phone. Scan a new code to connect again.'
            : 'Open Music on your computer, choose Phones, turn on the switch and scan the code. '
                  'Both devices must be on the same Wi-Fi.',
      ),
    ),
    Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
      child: FilledButton.icon(
        onPressed: _pairing ? null : () => _pair(Platform.scanCode),
        icon: const Icon(Icons.qr_code_scanner),
        label: Text(_pairing ? 'Connecting' : 'Scan the code'),
      ),
    ),
    Padding(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
      child: TextButton(
        onPressed: _pairing
            ? null
            : () => _pair(
                () async => (await Clipboard.getData(Clipboard.kTextPlain))?.text?.trim() ?? '',
              ),
        child: const Text('Paste a copied code'),
      ),
    ),
    if (_pairingProblem case final problem?)
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
        child: Text(problem, style: TextStyle(color: Theme.of(context).colorScheme.error)),
      ),
  ];

  List<Widget> _downloads(PhoneState state) {
    final download = state.download;
    return [
      ListTile(
        leading: const Icon(Icons.download_done),
        title: Text(
          state.downloaded == 0
              ? 'Nothing downloaded yet'
              : '${_songs(state.downloaded)} downloaded (${formatBytes(state.downloadedBytes)})',
        ),
        subtitle: const Text('To download a song or a search result, press and hold a song'),
      ),
      ..._progress(download, 'Downloading', state.downloadProblem, link.cancelDownloads),
      if (download == null && state.downloadProblem != null && state.waiting > 0)
        ListTile(title: Text('${_songs(state.waiting)} still waiting. The next sync tries again.')),
      if (state.computer != null && state.notDownloaded > state.waiting)
        ListTile(
          leading: const Icon(Icons.download),
          title: const Text('Download everything'),
          subtitle: Text(
            '${_songs(state.notDownloaded)}, ${formatBytes(state.notDownloadedBytes)}',
          ),
          onTap: () => _confirm(
            'Download ${_songs(state.notDownloaded)}? '
                'This takes ${formatBytes(state.notDownloadedBytes)} on this phone.',
            'Download',
            link.downloadAll,
          ),
        ),
      if (state.downloaded > 0)
        ListTile(
          leading: const Icon(Icons.delete_outline),
          title: const Text('Remove all downloads'),
          onTap: () => _confirm(
            'Remove ${_songs(state.downloaded)} from this phone? They stay on your computer.',
            'Remove',
            link.removeAllDownloads,
          ),
        ),
    ];
  }

  List<Widget> _uploads(PhoneState state) => [
    ListTile(
      leading: const Icon(Icons.upload_file),
      title: Text(
        state.onlyHere == 0
            ? 'All songs of this phone are on the computer'
            : '${_songs(state.onlyHere)} only on this phone (${formatBytes(state.onlyHereBytes)})',
      ),
      subtitle: const Text(
        'To copy a song, press and hold it. To play it on the computer, just tap it.',
      ),
    ),
    ..._progress(state.upload, 'Copying', state.uploadProblem, link.cancelCopying),
    if (state.onlyHere > 0 && state.upload == null)
      ListTile(
        leading: const Icon(Icons.upload),
        title: const Text('Copy everything'),
        subtitle: Text('${_songs(state.onlyHere)}, ${formatBytes(state.onlyHereBytes)}'),
        onTap: () => _confirm(
          'Copy ${_songs(state.onlyHere)} to the computer? '
              'This takes ${formatBytes(state.onlyHereBytes)} there.',
          'Copy',
          link.copyAllToComputer,
        ),
      ),
  ];

  /// How far [running] is, or why it stopped.
  List<Widget> _progress(
    DownloadState? running,
    String verb,
    SyncProblem? problem,
    Future<void> Function() cancel,
  ) {
    final text = switch (problem) {
      null => null,
      SyncProblem(kind: ProblemKind.unreachable) =>
        running == null ? 'Your computer cannot be reached' : 'Waiting for your computer',
      SyncProblem(kind: ProblemKind.notPaired) => 'The computer no longer accepts this phone',
      SyncProblem(kind: ProblemKind.noFolder) =>
        'The computer has no folder for songs from phones. Choose one there, under Phones.',
      SyncProblem(kind: ProblemKind.computerFull) => 'The computer has no space left',
      SyncProblem(kind: ProblemKind.computerTooOld) => 'Update Music on the computer first',
      SyncProblem(:final text) => text,
    };
    if (running == null) {
      return [
        if (text != null) ListTile(leading: const Icon(Icons.error_outline), title: Text(text)),
      ];
    }
    return [
      Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16),
        child: LinearProgressIndicator(
          value: running.bytesTotal == 0 ? null : running.bytesDone / running.bytesTotal,
        ),
      ),
      ListTile(
        title: Text(text ?? '$verb, ${_songs(running.tracksTotal - running.tracksDone)} left'),
        subtitle: Text('${formatBytes(running.bytesDone)} of ${formatBytes(running.bytesTotal)}'),
        trailing: TextButton(
          onPressed: () => orShowError(context, cancel),
          child: const Text('Cancel'),
        ),
      ),
    ];
  }

  static String _songs(int count) => count == 1 ? '1 song' : '$count songs';

  static String _syncText(PhoneState state) {
    if (state.syncing) return 'Syncing';
    if (state.comparing != null) return 'Looking for songs that are on both devices';
    final last = state.syncedAtMs;
    final synced = last == null
        ? 'Not synced yet'
        : 'Synced ${formatAge(DateTime.now().difference(DateTime.fromMillisecondsSinceEpoch(last)))}';
    return switch (state.syncProblem) {
      null => synced,
      SyncProblem(kind: ProblemKind.unreachable) =>
        '$synced. Your computer cannot be reached: check that it is on, that sharing is on, and '
            'that both are on the same Wi-Fi.',
      SyncProblem(kind: ProblemKind.notPaired) => synced,
      SyncProblem(:final text) => '$synced. Sync failed: $text',
    };
  }
}

class _Heading extends StatelessWidget {
  const _Heading(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(16, 16, 16, 0),
    child: Text(text, style: Theme.of(context).textTheme.titleSmall),
  );
}

/// What the computer plays, with buttons for it.
class _Playing extends StatelessWidget {
  const _Playing({required this.player});

  final PhonePlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) => player.computer == null
        ? const SizedBox.shrink()
        : Column(
            children: [
              ListTile(
                title: Text(player.title!, maxLines: 1, overflow: TextOverflow.ellipsis),
                subtitle: Text(
                  player.error ?? player.artist ?? '',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              ComputerModes(
                player: player,
                child: PlayerButtons(player: player),
              ),
              ComputerVolume(player: player),
            ],
          ),
  );
}
