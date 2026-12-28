# Списки блокировщика не храним в git: у них своя лицензия, и они часто меняются.
$data = Join-Path $PSScriptRoot '..\data'
New-Item -ItemType Directory -Force $data | Out-Null
$lists = @{
    easylist    = 'https://easylist.to/easylist/easylist.txt'
    easyprivacy = 'https://easylist.to/easylist/easyprivacy.txt'
    annoyance   = 'https://easylist.to/easylist/fanboy-annoyance.txt'
    ruadlist    = 'https://easylist-downloads.adblockplus.org/advblock.txt'
}
foreach ($name in $lists.Keys) {
    Invoke-WebRequest $lists[$name] -OutFile (Join-Path $data "$name.txt")
}
