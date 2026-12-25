import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'format.dart';
import 'phone/parts.dart';
import 'phone/phone_page.dart';
import 'phone/phone_theme.dart';
import 'phone_link.dart';
import 'platform.dart';
import 'rust/api/sync.dart';
import 'settings/settings_page.dart';
import 'theme.dart';

/// The user's computer: connecting it, and copying songs between it and this phone.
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
          'the firewall on your computer allows Sviri on private networks.',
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
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: link,
    builder: (context, _) {
      final state = link.state;
      if (state == null) return const Scaffold();
      final computer = state.computer;
      final lostPairing = state.syncProblem?.kind == ProblemKind.notPaired;
      final pairing = computer == null || lostPairing;
      return PhonePage(
        title: computer == null ? 'Connect my computer' : 'My computer',
        bottom: pairing ? _scan() : null,
        children: [
          if (computer != null) _computer(computer, state, lost: lostPairing),
          if (pairing) ..._steps(lostPairing ? computer : null),
          if (computer != null || state.downloaded > 0)
            SettingsGroup(title: 'Copy songs to this phone', children: _downloads(state)),
          if (computer != null) ...[
            SettingsGroup(title: 'Copy songs to $computer', children: _uploads(state)),
            SettingsGroup(
              title: 'Connection',
              children: [
                ListTile(
                  leading: const Icon(Icons.link_off),
                  title: const Text('Disconnect from this computer'),
                  subtitle: const Text('Downloaded songs stay on this phone'),
                  onTap: () => _confirm(
                    'Songs you have downloaded stay on this phone. The others disappear from it.',
                    'Disconnect',
                    link.unpair,
                  ),
                ),
              ],
            ),
          ],
        ],
      );
    },
  );

  Widget _computer(String name, PhoneState state, {required bool lost}) => Container(
    margin: const EdgeInsets.fromLTRB(16, 12, 16, 4),
    padding: const EdgeInsets.fromLTRB(20, 16, 8, 16),
    decoration: BoxDecoration(color: SviriColors.burgundy, borderRadius: BorderRadius.circular(20)),
    child: Column(
      children: [
        Row(
          children: [
            const Icon(Icons.laptop_rounded, size: 32, color: SviriColors.peach),
            const SizedBox(width: 18),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: 2,
                children: [
                  Text(
                    name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontSize: 20,
                      fontWeight: FontWeight.w700,
                      color: onBurgundy,
                    ),
                  ),
                  Text(
                    lost ? 'No longer accepts this phone' : _syncText(state),
                    style: const TextStyle(fontSize: 14.5, color: SviriColors.peach),
                  ),
                ],
              ),
            ),
            IconButton(
              tooltip: 'Sync now',
              style: IconButton.styleFrom(foregroundColor: SviriColors.peach),
              icon: const Icon(Icons.sync),
              onPressed: state.syncing ? null : link.syncNow,
            ),
          ],
        ),
        if (state.comparing case final comparing?)
          Padding(
            padding: const EdgeInsets.only(top: 14, right: 12),
            child: LinearProgressIndicator(
              value: comparing,
              color: SviriColors.peach,
              backgroundColor: unplayed,
            ),
          ),
      ],
    ),
  );

  /// How to connect. [lost] is a computer that no longer accepts this phone.
  List<Widget> _steps(String? lost) => [
    if (lost == null)
      Container(
        height: 150,
        margin: const EdgeInsets.fromLTRB(20, 12, 20, 12),
        decoration: BoxDecoration(
          color: SviriColors.burgundy,
          borderRadius: BorderRadius.circular(20),
        ),
        child: const Row(
          mainAxisAlignment: MainAxisAlignment.center,
          crossAxisAlignment: CrossAxisAlignment.end,
          spacing: 28,
          children: [
            Padding(
              padding: EdgeInsets.only(bottom: 22),
              child: Icon(Icons.laptop_rounded, size: 104, color: SviriColors.peach),
            ),
            Padding(
              padding: EdgeInsets.only(bottom: 38),
              child: Icon(Icons.smartphone_rounded, size: 58, color: SviriColors.peach),
            ),
          ],
        ),
      )
    else
      Padding(
        padding: const EdgeInsets.fromLTRB(22, 14, 22, 0),
        child: Text(
          '$lost no longer accepts this phone. Scan a new code to connect again.',
          style: const TextStyle(fontSize: 16, height: 1.4),
        ),
      ),
    const _Step(1, 'Open Sviri on your computer and choose ', 'Phones', '.'),
    const _Step(2, 'Turn on ', 'Let my phones control this computer', '.'),
    const _Step(3, 'Scan the code it shows. Both devices must be on the same Wi-Fi.'),
  ];

  Widget _scan() => Padding(
    padding: const EdgeInsets.fromLTRB(20, 8, 20, 8),
    child: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_pairing)
          const Padding(padding: EdgeInsets.only(bottom: 14), child: LinearProgressIndicator()),
        if (_pairingProblem case final problem?)
          Padding(
            padding: const EdgeInsets.only(bottom: 14),
            child: Text(
              problem,
              style: TextStyle(fontSize: 15, color: Theme.of(context).colorScheme.error),
            ),
          ),
        LargeButton(
          label: _pairing ? 'Connecting' : 'Scan the code',
          icon: Icons.qr_code_scanner,
          onPressed: _pairing ? null : () => _pair(Platform.scanCode),
        ),
        TextButton(
          onPressed: _pairing
              ? null
              : () => _pair(
                  () async => (await Clipboard.getData(Clipboard.kTextPlain))?.text?.trim() ?? '',
                ),
          child: const Text('Paste a copied code'),
        ),
      ],
    ),
  );

  List<Widget> _downloads(PhoneState state) {
    final download = state.download;
    final more = state.computer != null && state.notDownloaded > state.waiting;
    return [
      ..._progress(download, 'Downloading', state.downloadProblem, link.cancelDownloads),
      if (download == null && state.downloadProblem != null && state.waiting > 0)
        ListTile(title: Text('${_songs(state.waiting)} still waiting. The next sync tries again.')),
      if (more)
        ListTile(
          leading: const Icon(Icons.download_rounded),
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
          subtitle: Text(
            '${_songs(state.downloaded)}, ${formatBytes(state.downloadedBytes)} on this phone',
          ),
          onTap: () => _confirm(
            'Remove ${_songs(state.downloaded)} from this phone? They stay on your computer.',
            'Remove',
            link.removeAllDownloads,
          ),
        )
      else if (!more && download == null)
        const ListTile(title: Text('Nothing to download')),
    ];
  }

  List<Widget> _uploads(PhoneState state) => [
    ..._progress(state.upload, 'Copying', state.uploadProblem, link.cancelCopying),
    if (state.onlyHere == 0)
      const ListTile(
        leading: Icon(Icons.check),
        title: Text('All songs of this phone are on the computer'),
      )
    else if (state.upload == null)
      ListTile(
        leading: const Icon(Icons.upload_rounded),
        title: const Text('Copy everything'),
        subtitle: Text(
          '${_songs(state.onlyHere)} only on this phone, ${formatBytes(state.onlyHereBytes)}',
        ),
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
      SyncProblem(kind: ProblemKind.computerTooOld) => 'Update Sviri on the computer first',
      SyncProblem(:final text) => text,
    };
    if (running == null) {
      return [
        if (text != null) ListTile(leading: const Icon(Icons.error_outline), title: Text(text)),
      ];
    }
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(18, 16, 18, 0),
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

class _Step extends StatelessWidget {
  const _Step(this.number, this.text, [this.name = '', this.end = '']);

  final int number;
  final String text;

  /// Something to look for on the computer.
  final String name;
  final String end;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 14, 20, 0),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 14,
      children: [
        Container(
          width: 30,
          height: 30,
          alignment: Alignment.center,
          decoration: BoxDecoration(color: context.quietButton, shape: BoxShape.circle),
          child: Text(
            '$number',
            style: TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w700,
              color: context.colors.primary,
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.only(top: 3),
            child: Text.rich(
              TextSpan(
                children: [
                  TextSpan(text: text),
                  TextSpan(
                    text: name,
                    style: const TextStyle(fontWeight: FontWeight.w700),
                  ),
                  TextSpan(text: end),
                ],
              ),
              style: const TextStyle(fontSize: 16, height: 1.45),
            ),
          ),
        ),
      ],
    ),
  );
}
