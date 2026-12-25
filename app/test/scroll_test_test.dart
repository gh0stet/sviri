import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:music_app/src/scroll_test.dart';

FrameTiming frame(int vsyncUs) => FrameTiming(
  vsyncStart: vsyncUs,
  buildStart: vsyncUs,
  buildFinish: vsyncUs + 1000,
  rasterStart: vsyncUs + 1000,
  rasterFinish: vsyncUs + 2000,
  rasterFinishWallTime: vsyncUs + 2000,
);

void main() {
  test('a steady 60 Hz run misses nothing, even with vsync jitter', () {
    final frames = [for (var i = 0; i < 100; i++) frame(i * 16667 + (i.isEven ? 900 : 0))];
    expect(ScrollResult.from(frames, 60).missed, 0);
  });

  test('a gap of three refreshes is two missed frames', () {
    final result = ScrollResult.from([frame(0), frame(16667), frame(16667 * 4)], 60);
    expect(result.missed, 2);
    expect(result.passed, isFalse);
  });
}
