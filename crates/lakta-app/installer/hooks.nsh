; Lakta's extra install and uninstall steps. Tauri's NSIS template calls these.
; All four macros must exist, even the empty ones.

!macro NSIS_HOOK_PREINSTALL
!macroend

!macro NSIS_HOOK_POSTINSTALL
!macroend

; Turn off "Start with Windows" whenever Lakta is uninstalled, whatever the
; user does with the data checkbox. An update keeps it. Tauri removes a value
; named after the product too; this one states it outright, because the app
; writes this exact value (lakta-windows autostart.rs).
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Lakta"
  ${EndIf}
!macroend

; Tauri's "delete the application data" checkbox only removes the folders
; named after the app identifier. Lakta keeps its index, tags, settings,
; thumbnails and WebView2 profile in %LOCALAPPDATA%\Lakta, so remove that
; folder when the box is ticked. Never on an update.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$LOCALAPPDATA\Lakta"
  ${EndIf}
!macroend
