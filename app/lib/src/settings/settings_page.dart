import 'package:material_ui/material_ui.dart';

/// Everything the user can change, one group per subject. Each group is a file in this folder, and
/// `desktop_settings.dart` and `phone_settings.dart` say which ones a device has. To add a setting,
/// add a tile to its group.
class SettingsPage extends StatelessWidget {
  const SettingsPage({super.key, required this.groups});

  final List<Widget> groups;

  static Future<void> show(BuildContext context, List<Widget> groups) => Navigator.push(
    context,
    MaterialPageRoute<void>(builder: (_) => SettingsPage(groups: groups)),
  );

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Settings')),
    body: SingleChildScrollView(
      padding: const EdgeInsets.only(bottom: 32),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 640),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: groups),
        ),
      ),
    ),
  );
}

class SettingsGroup extends StatelessWidget {
  const SettingsGroup({super.key, required this.title, required this.children});

  final String title;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 24, 16, 4),
        child: Semantics(
          header: true,
          child: Text(
            title,
            style: Theme.of(context).textTheme.titleSmall
                ?.copyWith(color: Theme.of(context).colorScheme.primary),
          ),
        ),
      ),
      ...children,
    ],
  );
}

/// One of several values. Shows the current one, and the others when it is tapped.
class ChoiceTile<T> extends StatelessWidget {
  const ChoiceTile({
    super.key,
    required this.title,
    required this.value,
    required this.choices,
    required this.onChanged,
    this.note,
  });

  final String title;
  final T value;

  /// Each value with its name.
  final Map<T, String> choices;
  final ValueChanged<T> onChanged;

  /// Said above the choices.
  final String? note;

  @override
  Widget build(BuildContext context) => ListTile(
    title: Text(title),
    subtitle: Text(choices[value]!),
    onTap: () async {
      final chosen = await showDialog<T>(
        context: context,
        builder: (context) => SimpleDialog(
          title: Text(title),
          children: [
            if (note case final note?)
              Padding(
                padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 400),
                  child: Text(note),
                ),
              ),
            RadioGroup<T>(
              groupValue: value,
              onChanged: (chosen) => Navigator.pop(context, chosen),
              child: Column(
                children: [
                  for (final MapEntry(:key, value: name) in choices.entries)
                    RadioListTile<T>(value: key, title: Text(name)),
                ],
              ),
            ),
          ],
        ),
      );
      if (chosen != null) onChanged(chosen);
    },
  );
}
