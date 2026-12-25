#ifndef RUNNER_BRIDGE_H_
#define RUNNER_BRIDGE_H_

// What the runner calls in music_bridge.dll itself. Everything else goes
// through Dart.

// The app starts itself with administrator rights to change its firewall rules,
// see the firewall folder. Returns false if the command line is not about that.
bool RunFirewallCommand(const wchar_t *command_line, int *exit_code);

// Plays the songs in the folder of a file, starting with that file. Works before
// Flutter has started, and returns before the file is opened. The path has to be
// absolute.
void OpenFile(const wchar_t *path);

#endif  // RUNNER_BRIDGE_H_
