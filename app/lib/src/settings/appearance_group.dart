import 'package:material_ui/material_ui.dart';

import '../settings.dart';
import 'settings_page.dart';

const themeSetting = Setting('theme', ThemeMode.system, ThemeMode.values);

class AppearanceGroup extends StatelessWidget {
  const AppearanceGroup({super.key, required this.settings});

  final Settings settings;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Appearance',
    children: [
      ListenableBuilder(
        listenable: settings,
        builder: (context, _) => ChoiceTile(
          title: 'Theme',
          value: settings.get(themeSetting),
          choices: const {
            ThemeMode.system: 'Same as the system',
            ThemeMode.light: 'Light',
            ThemeMode.dark: 'Dark',
          },
          onChanged: (theme) => settings.set(themeSetting, theme),
        ),
      ),
    ],
  );
}
