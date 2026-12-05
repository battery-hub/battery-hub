; Battery Hub's own steps in Tauri's NSIS installer (tauri.conf.json: bundle > windows > nsis >
; installerHooks). The work itself is done by the app (src/install.rs), where it can be tested.
;
; Started by electron-updater, for the switch-over from the Electron app (3.0.0):
;  - its "Restart and install" button runs this installer as `--updated --force-run`. The installer
;    starts itself again as /P /R: only a progress bar, then the app starts with its window open,
;    as with Tauri's own updater;
;  - quitting the Electron app with the update downloaded runs it as `--updated /S`: silent (NSIS's
;    own /S switch), and the app isn't started.
;
; Before the files go in, `--migrate` (the final app only; the preview moves nothing) closes and
; silently uninstalls the Electron app and the side-by-side preview, keeping their settings, and
; moves start-with-Windows to the new app. Afterwards `--write-manifest` writes package-manifest.json.
; The uninstaller takes away what the app added outside its folder.

; Tests build with a hooks file that defines this first (for example "--dry-run"), so an
; installer tried on a PC with the Electron app on it moves nothing. A test build of the final app
; also needs a product name of its own: under "Battery Hub", Tauri's own steps would take over the
; Electron app's Start menu shortcut and start-with-Windows value.
!ifndef BATTERY_HUB_MIGRATE_ARGS
  !define BATTERY_HUB_MIGRATE_ARGS ""
!endif

!define MUI_CUSTOMFUNCTION_GUIINIT BatteryHubGuiInit

Function BatteryHubGuiInit
  ClearErrors
  ${GetOptions} $CMDLINE "--updated" $R9
  ${IfNot} ${Errors}
    ; --show: the window opens (the button was pressed in the window), even if the settings
    ; brought over from the Electron app say to start in the tray.
    Exec '"$EXEPATH" /P /R /ARGS --show'
    Quit
  ${EndIf}
FunctionEnd

; The "Run" box on the installer's last page: the same, the window opens whatever the startup
; setting. Inside a macro because MAINBINARYNAME is defined only after this file is included.
!macro NSIS_HOOK_PREFINISHPAGE
  Function BatteryHubRun
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "--show"
  FunctionEnd
  !undef MUI_FINISHPAGE_RUN_FUNCTION
  !define MUI_FINISHPAGE_RUN_FUNCTION BatteryHubRun
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; A first install of this app is never an update, even when an updater says so: the beta's
  ; updater starts the 3.0.0 installer with /UPDATE, and Tauri skips the Start menu and desktop
  ; shortcuts in update mode, while the uninstallers below take the old ones away.
  ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
  ${If} $0 == ""
    StrCpy $UpdateMode 0
  ${EndIf}

  ; The new app, unpacked on its own for this one step (NSIS stores its bytes once).
  InitPluginsDir
  File "/oname=$PLUGINSDIR\battery-hub-setup.exe" "${MAINBINARYSRCPATH}"
  ExecWait '"$PLUGINSDIR\battery-hub-setup.exe" --migrate "$INSTDIR\${MAINBINARYNAME}.exe" ${BATTERY_HUB_MIGRATE_ARGS}' $0
  Delete "$PLUGINSDIR\battery-hub-setup.exe"
  ; 10: it uninstalled an app, whose uninstaller took the "Battery Hub" shortcuts with it; Tauri
  ; makes this app's again only outside update mode (install.rs REMOVED_AN_APP).
  ${If} $0 = 10
    StrCpy $UpdateMode 0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --write-manifest' $0
!macroend

; Uninstalling. The app's own clean-up runs once the files are gone (POSTUNINSTALL runs only then),
; so an uninstall stopped at "Battery Hub is running" changes nothing; it runs from a copy.
Var BatteryHubRunValue

!macro NSIS_HOOK_PREUNINSTALL
  InitPluginsDir
  CopyFiles /SILENT "$INSTDIR\${MAINBINARYNAME}.exe" "$PLUGINSDIR\battery-hub-uninstall.exe"
  ; Tauri's uninstaller deletes the start-with-Windows value named after the product, which for the
  ; final app is also the Electron app's ("Battery Hub"): kept, to put back one that isn't this
  ; copy's (the Electron app installed again, to go back to it).
  ReadRegStr $BatteryHubRunValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Not when an update replaces this copy: it stays the same app.
  ${If} $UpdateMode <> 1
    ExecWait '"$PLUGINSDIR\battery-hub-uninstall.exe" --uninstall "$INSTDIR\${MAINBINARYNAME}.exe"' $0
    StrLen $1 '"$INSTDIR\'
    StrCpy $2 $BatteryHubRunValue $1
    ${If} $BatteryHubRunValue != ""
    ${AndIf} $2 != '"$INSTDIR\'
      WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}" $BatteryHubRunValue
    ${EndIf}
  ${EndIf}
  Delete "$PLUGINSDIR\battery-hub-uninstall.exe"
  Delete "$INSTDIR\package-manifest.json"
  RMDir "$INSTDIR"

  ; "Delete the application data" ticked: the app's settings too (Tauri's own step only knows the
  ; folders named after the identifier), unless the other Rust app (beta or final) is still
  ; installed: it keeps its settings in the same folder. The Electron app's are never touched.
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    !if "${PRODUCTNAME}" == "Battery Hub"
      ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Battery Hub (Rust)" "UninstallString"
    !else
      ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Battery Hub" "UninstallString"
    !endif
    ${If} $0 == ""
      SetShellVarContext current
      RMDir /r "$APPDATA\battery-hub-rust"
    ${EndIf}
  ${EndIf}
!macroend
