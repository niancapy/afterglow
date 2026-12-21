#!/usr/bin/env bash
set -euo pipefail

export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
for bin in "$ANDROID_HOME/cmdline-tools/latest/bin" "$ANDROID_HOME"/cmdline-tools/*/bin; do
  [[ -x "$bin/sdkmanager" ]] && break
done
if [[ ! -x "$bin/sdkmanager" ]]; then
  echo "::error::No executable sdkmanager under $ANDROID_HOME/cmdline-tools" >&2
  exit 1
fi
export PATH="$bin:$PATH"

# Keep yes's SIGPIPE out of pipefail while propagating sdkmanager failures.
sdkmanager --licenses < <(yes)
ndk=29.0.14206865
sdkmanager --install 'platforms;android-37.0' 'platforms;android-36' \
  'build-tools;37.0.0' 'build-tools;36.0.0' 'platform-tools' "ndk;$ndk"

printf '%s\n' "$bin" "$ANDROID_HOME/platform-tools" "$ANDROID_HOME/build-tools/37.0.0" >> "$GITHUB_PATH"
{
  echo "ANDROID_HOME=$ANDROID_HOME"
  echo "ANDROID_SDK_ROOT=$ANDROID_SDK_ROOT"
  for key in NDK_HOME ANDROID_NDK ANDROID_NDK_HOME ANDROID_NDK_ROOT; do
    echo "$key=$ANDROID_HOME/ndk/$ndk"
  done
} >> "$GITHUB_ENV"
