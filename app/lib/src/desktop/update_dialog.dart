import 'package:material_ui/material_ui.dart';

import 'updater.dart';

/// Shows which version this is, and leads to the next one.
class UpdateDialog extends StatelessWidget {
  const UpdateDialog({super.key, required this.updater});

  final Updater updater;

  static Future<void> show(BuildContext context, Updater updater) => showDialog<void>(
    context: context,
    builder: (_) => UpdateDialog(updater: updater),
  );

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: updater,
    builder: (context, _) {
      final release = updater.release;
      return AlertDialog(
        title: Text('Music ${updater.version}'),
        content: SizedBox(
          width: 460,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: 12,
              children: [
                if (release != null) ...[
                  Text('Version ${release.version} is available.'),
                  if (release.notes.isNotEmpty) Text(release.notes),
                  const Text(
                    'The app closes, updates and opens again. Your library, playlists and '
                    'settings stay as they are.',
                  ),
                ],
                if (updater.step == UpdateStep.upToDate) const Text('This is the newest version.'),
                if (updater.step == UpdateStep.checking) const LinearProgressIndicator(),
                if (updater.step == UpdateStep.downloading && release != null) ...[
                  LinearProgressIndicator(value: updater.downloaded / release.size),
                  Text('${_megabytes(updater.downloaded)} of ${_megabytes(release.size)} MB'),
                ],
                if (updater.step == UpdateStep.installing) const Text('Starting the installer…'),
                if (updater.error case final error?)
                  Text(error, style: TextStyle(color: Theme.of(context).colorScheme.error)),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('Check once a day'),
                  subtitle: const Text(
                    'Asks GitHub for the newest version. GitHub sees your IP address, as with any '
                    'download. Nothing about you or your music is sent.',
                  ),
                  value: updater.automatic,
                  onChanged: updater.setAutomatic,
                ),
              ],
            ),
          ),
        ),
        actions: [
          if (updater.step == UpdateStep.downloading)
            TextButton(onPressed: updater.cancelDownload, child: const Text('Cancel'))
          else
            TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close')),
          if (release == null)
            FilledButton(
              onPressed: updater.busy ? null : updater.check,
              child: const Text('Check for updates'),
            )
          else
            FilledButton(
              onPressed: updater.busy ? null : updater.install,
              child: const Text('Update and restart'),
            ),
        ],
      );
    },
  );

  static String _megabytes(int bytes) => (bytes / 1e6).toStringAsFixed(1);
}
