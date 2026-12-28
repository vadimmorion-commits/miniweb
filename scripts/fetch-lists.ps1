# Списки блокировщика не храним в git: у них своя лицензия, и они часто меняются.
$data = Join-Path $PSScriptRoot '..\data'
New-Item -ItemType Directory -Force $data | Out-Null
$ubo = 'https://ublockorigin.github.io/uAssets/filters'
$lists = @{
    easylist    = @('https://easylist.to/easylist/easylist.txt')
    easyprivacy = @('https://easylist.to/easylist/easyprivacy.txt')
    annoyance   = @('https://easylist.to/easylist/fanboy-annoyance.txt')
    ruadlist    = @('https://easylist-downloads.adblockplus.org/advblock.txt')
    ublock      = @("$ubo/filters.min.txt", "$ubo/quick-fixes.min.txt", "$ubo/unbreak.min.txt")
}
foreach ($name in $lists.Keys) {
    $text = ($lists[$name] | ForEach-Object { (Invoke-WebRequest $_).Content }) -join "`n"
    Set-Content -NoNewline -Encoding utf8NoBOM (Join-Path $data "$name.txt") $text
}
node (Join-Path $PSScriptRoot 'build-scriptlets.mjs')
