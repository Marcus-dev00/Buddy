if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "BuddyBuildTarget"
}
& cargo @args
exit $LASTEXITCODE
