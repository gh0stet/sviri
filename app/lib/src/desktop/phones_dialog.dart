import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../rust/api/firewall.dart';
import '../rust/api/sync.dart';
import 'desktop_sync.dart';

/// The phones that control this computer: who is connected, adding and removing them, and where
/// the songs that they copy go.
class PhonesDialog extends StatefulWidget {
  const PhonesDialog({super.key, required this.sync});

  final DesktopSync sync;

  static Future<void> show(BuildContext context, DesktopSync sync) => showDialog<void>(
    context: context,
    builder: (_) => PhonesDialog(sync: sync),
  );

  @override
  State<PhonesDialog> createState() => _PhonesDialogState();
}

class _PhonesDialogState extends State<PhonesDialog> {
  DesktopSync get sync => widget.sync;

  /// The user comes back from the question or the settings of Windows.
  late final AppLifecycleListener _resumed;

  @override
  void initState() {
    super.initState();
    _resumed = AppLifecycleListener(onResume: sync.checkFirewall);
    sync
      ..checkFirewall()
      ..refreshPhoneFolder();
    if (sync.running && sync.phones.isEmpty) sync.startPairing();
  }

  @override
  void dispose() {
    _resumed.dispose();
    // A code that nobody can see must not work.
    sync.stopPairing();
    super.dispose();
  }

  Future<void> _setOn(bool on) async {
    await sync.setOn(on);
    if (mounted && on && sync.phones.isEmpty) await sync.startPairing();
  }

  Future<void> _pickFolder() async {
    final path = await getDirectoryPath(
      initialDirectory: sync.phoneFolder,
      confirmButtonText: 'Use this folder',
    );
    if (path != null) await sync.setPhoneFolder(path);
  }

  /// Those that are connected come first.
  List<Widget> _phones() {
    final connected = sync.player?.phones ?? const <String>[];
    return [
      for (final here in [true, false])
        for (final phone in sync.phones)
          if (connected.contains(phone.id) == here)
            _PhoneTile(sync: sync, phone: phone, connected: here),
    ];
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([sync, sync.player]),
    builder: (context, _) => AlertDialog(
      title: const Text('Phones'),
      content: SizedBox(
        width: 500,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Let my phones control this computer'),
                subtitle: const Text(
                  'Phones choose and skip songs here, play their own songs on this computer, and '
                  'copy songs both ways. Works on your home network while this app is open.',
                ),
                value: sync.on,
                onChanged: _setOn,
              ),
              if (sync.error case final error?)
                Text(error, style: TextStyle(color: Theme.of(context).colorScheme.error)),
              if (sync.running) ...[
                if (sync.access != FirewallAccess.open) _FirewallNotice(sync: sync),
                ..._phones(),
                const SizedBox(height: 16),
                if (sync.code case final code?)
                  _Pairing(code: code)
                else
                  Align(
                    alignment: Alignment.centerLeft,
                    child: FilledButton.tonalIcon(
                      onPressed: sync.startPairing,
                      icon: const Icon(Icons.qr_code),
                      label: const Text('Add a phone'),
                    ),
                  ),
                if (sync.phones.isNotEmpty) ...[
                  const Divider(height: 32),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: const Icon(Icons.folder_outlined),
                    title: const Text('Songs copied from phones go to'),
                    subtitle: Text(
                      sync.phoneFolder ?? 'No folder yet. Phones cannot copy songs here.',
                    ),
                    trailing: TextButton(
                      onPressed: _pickFolder,
                      child: Text(sync.phoneFolder == null ? 'Choose' : 'Change'),
                    ),
                  ),
                ],
              ],
            ],
          ),
        ),
      ),
      actions: [TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))],
    ),
  );
}

/// Says why phones cannot connect, and what helps.
class _FirewallNotice extends StatelessWidget {
  const _FirewallNotice({required this.sync});

  final DesktopSync sync;

  @override
  Widget build(BuildContext context) {
    final (text, button) = switch (sync.access) {
      FirewallAccess.open => ('', null),
      FirewallAccess.blocked => (
        'Windows Firewall keeps your phones out. '
            'The button lets them in on private networks. Windows asks for your permission.',
        FilledButton(onPressed: sync.fixFirewall, child: const Text('Fix firewall')),
      ),
      FirewallAccess.publicNetwork => (
        'Windows treats this network as public and keeps your phones out. If this is your home '
            'network, open its properties in the settings and choose "Private network".',
        FilledButton(
          onPressed: sync.firewall.openNetworkSettings,
          child: const Text('Open network settings'),
        ),
      ),
      FirewallAccess.blocksEverything => (
        'Windows Firewall is set to block all incoming connections. Turn that off for private '
            'networks in Windows Security, under "Firewall & network protection".',
        null,
      ),
    };
    final colors = Theme.of(context).colorScheme;
    return Card(
      color: colors.errorContainer,
      margin: const EdgeInsets.symmetric(vertical: 8),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 12,
          children: [
            Text(text, style: TextStyle(color: colors.onErrorContainer)),
            ?button,
          ],
        ),
      ),
    );
  }
}

class _PhoneTile extends StatelessWidget {
  const _PhoneTile({required this.sync, required this.phone, required this.connected});

  final DesktopSync sync;
  final PairedPhone phone;
  final bool connected;

  @override
  Widget build(BuildContext context) {
    final date = DateTime.fromMillisecondsSinceEpoch(phone.pairedAtMs);
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: Icon(
        Icons.smartphone,
        color: connected ? Theme.of(context).colorScheme.primary : null,
      ),
      title: Text(phone.name, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        connected
            ? 'Connected, can control the music'
            : 'Added ${MaterialLocalizations.of(context).formatMediumDate(date)}',
      ),
      trailing: IconButton(
        tooltip: 'Remove this phone. It keeps the songs it has downloaded.',
        icon: const Icon(Icons.close),
        onPressed: () => sync.remove(phone),
      ),
    );
  }
}

class _Pairing extends StatelessWidget {
  const _Pairing({required this.code});

  final PairingQr code;

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    spacing: 20,
    children: [
      Semantics(
        label: 'Pairing code',
        image: true,
        child: CustomPaint(size: const Size.square(220), painter: _QrPainter(code)),
      ),
      Expanded(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 12,
          children: [
            const Text(
              'On your phone, open Music, tap the computer button at the top and scan this code.',
            ),
            const Text(
              'If Windows asks about network access, allow it for private networks. '
              'Otherwise the phone cannot connect.',
            ),
            TextButton(
              onPressed: () => Clipboard.setData(ClipboardData(text: code.text)),
              child: const Text('Copy as text'),
            ),
          ],
        ),
      ),
    ],
  );
}

class _QrPainter extends CustomPainter {
  _QrPainter(this.code);

  /// Scanners need this much white around the code, also in the dark theme.
  static const _border = 4;

  final PairingQr code;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = const Color(0xFFFFFFFF));
    final module = size.width / (code.size + 2 * _border);
    // One path, so that no hairlines show between the modules.
    final black = Path();
    for (var i = 0; i < code.modules.length; i++) {
      if (!code.modules[i]) continue;
      final (x, y) = (_border + i % code.size, _border + i ~/ code.size);
      black.addRect(Rect.fromLTWH(x * module, y * module, module, module));
    }
    canvas.drawPath(black, Paint()..color = const Color(0xFF000000));
  }

  @override
  bool shouldRepaint(_QrPainter old) => old.code != code;
}
