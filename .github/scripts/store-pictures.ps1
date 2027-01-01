# Replaces the screenshots on the Microsoft Store page with the ones in packaging/store/screenshots
# (in the order of their names) and sends the page for certification. The app package, the texts and the
# logos stay as they are in the last published submission. It goes live once Microsoft certifies it.
# Needs TENANT, CLIENT, SECRET and PRODUCT_ID; API and LOGIN only for a test against a stand-in server.
$ErrorActionPreference = 'Stop'
$api = if ($env:API) { $env:API } else { 'https://manage.devcenter.microsoft.com' }
$login = if ($env:LOGIN) { $env:LOGIN } else { 'https://login.microsoftonline.com' }
$app = "$api/v1.0/my/applications/$env:PRODUCT_ID"
$files = @(Get-ChildItem packaging/store/screenshots/*.png | Sort-Object Name)
if ($files.Count -lt 1 -or $files.Count -gt 10) { throw "The Store takes 1 to 10 screenshots, found $($files.Count)" }

$token = (Invoke-RestMethod -Method Post -Uri "$login/$env:TENANT/oauth2/token" -Body @{
  grant_type = 'client_credentials'; client_id = $env:CLIENT; client_secret = $env:SECRET; resource = 'https://manage.devcenter.microsoft.com' }).access_token
$auth = @{ Authorization = "Bearer $token" }

# An unfinished submission is someone else's work in progress: never replaced from here.
$pending = (Invoke-RestMethod -Uri $app -Headers $auth).pendingApplicationSubmission
if ($pending) { throw "There is already an unfinished submission ($($pending.id)) in Partner Center" }

$sub = Invoke-RestMethod -Method Post -Uri "$app/submissions" -Headers $auth -ContentType 'application/json' -Body ''
Write-Host "New submission $($sub.id), a copy of the published one"
$sent = $false
try {
  foreach ($lang in $sub.listings.PSObject.Properties.Name) {
    $listing = $sub.listings.$lang.baseListing
    $keep = @($listing.images | Where-Object { $_.imageType -ne 'Screenshot' })
    $old = @($listing.images | Where-Object { $_.imageType -eq 'Screenshot' })
    foreach ($image in $old) { $image.fileStatus = 'PendingDelete' }
    $new = @($files | ForEach-Object { [pscustomobject]@{ fileName = $_.Name; fileStatus = 'PendingUpload'; imageType = 'Screenshot' } })
    $listing.images = @($new) + @($old) + @($keep)
    Write-Host "${lang}: $($new.Count) new screenshots, $($old.Count) old ones out, $($keep.Count) logos kept"
  }
  $sub.targetPublishMode = 'Immediate'
  $packages = ($sub.applicationPackages | ForEach-Object { "$($_.fileName) $($_.version) $($_.fileStatus)" }) -join ', '
  Write-Host "Packages, unchanged: $packages"
  $body = [Text.Encoding]::UTF8.GetBytes(($sub | ConvertTo-Json -Depth 100 -Compress))
  $null = Invoke-RestMethod -Method Put -Uri "$app/submissions/$($sub.id)" -Headers $auth -ContentType 'application/json; charset=utf-8' -Body $body

  $zip = Join-Path ([IO.Path]::GetTempPath()) "store-pictures-$($sub.id).zip"
  Compress-Archive -Path $files.FullName -DestinationPath $zip -Force
  $null = Invoke-WebRequest -UseBasicParsing -Method Put -Uri ($sub.fileUploadUrl -replace '\+', '%2B') -Headers @{ 'x-ms-blob-type' = 'BlockBlob' } -ContentType 'application/zip' -InFile $zip

  $null = Invoke-RestMethod -Method Post -Uri "$app/submissions/$($sub.id)/commit" -Headers $auth -ContentType 'application/json' -Body ''
  $sent = $true
} finally {
  # A half-made submission would block the next one.
  if (-not $sent) { Invoke-RestMethod -Method Delete -Uri "$app/submissions/$($sub.id)" -Headers $auth | Out-Null; Write-Host 'Nothing was sent; the unfinished submission is deleted.' }
}

$wait = if ($env:API) { 0 } else { 20 }
for ($i = 0; $i -lt 30; $i++) {
  $state = Invoke-RestMethod -Uri "$app/submissions/$($sub.id)/status" -Headers $auth
  Write-Host $state.status
  if ($state.status -ne 'CommitStarted') { break }
  Start-Sleep -Seconds $wait
}
foreach ($e in @($state.statusDetails.errors)) { if ($e) { Write-Host "$($e.code): $($e.details)" } }
if ($state.status -in 'CommitStarted', 'CommitFailed', 'Canceled') { throw "The Store did not take it: $($state.status)" }
