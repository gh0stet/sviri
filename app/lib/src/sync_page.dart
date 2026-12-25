import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'format.dart';
import 'phone_link.dart';
import 'platform.dart';
import 'rust/api/sync.dart';

/// Connects the phone to a computer, and shows what is synced and downloaded.
class SyncPage extends StatefulWidget {
  const SyncPage({super.key, required this.link, this.code});

  final PhoneLink link;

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
    appBar: AppBar(title: const Text('Music from my computer')),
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
              const Divider(),
            ],
            if (computer != null || state.downloaded > 0) ..._downloads(state),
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
            : 'Open Music on your computer, choose Phones, turn on sharing and scan the code. '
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
    final left = download == null ? 0 : download.tracksTotal - download.tracksDone;
    final problem = switch (state.downloadProblem) {
      null => null,
      SyncProblem(kind: ProblemKind.unreachable) =>
        download == null ? 'Your computer cannot be reached' : 'Waiting for your computer',
      SyncProblem(kind: ProblemKind.notPaired) => 'The computer no longer accepts this phone',
      SyncProblem(:final text) => text,
    };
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
      if (download != null) ...[
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: LinearProgressIndicator(
            value: download.bytesTotal == 0 ? null : download.bytesDone / download.bytesTotal,
          ),
        ),
        ListTile(
          title: Text(problem ?? 'Downloading, ${_songs(left)} left'),
          subtitle: Text(
            '${formatBytes(download.bytesDone)} of ${formatBytes(download.bytesTotal)}',
          ),
          trailing: TextButton(
            onPressed: () => orShowError(context, link.cancelDownloads),
            child: const Text('Cancel'),
          ),
        ),
      ] else if (problem != null)
        ListTile(
          leading: const Icon(Icons.error_outline),
          title: Text(problem),
          subtitle: state.waiting == 0
              ? null
              : Text('${_songs(state.waiting)} still waiting. The next sync tries again.'),
        ),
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
