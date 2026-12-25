; The app puts itself on the PATH; its uninstaller takes it off again. The app does it, because
; the texts of an installer are too short for a long PATH.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\tether.exe" --no-word'
  Pop $0
  ; What Tether runs and wrote goes last, once the person has agreed to close the app: here they can
  ; still cancel. The program is gone by then, so a copy does it. Not when a newer version is put in
  ; the place of this one. Its setup starts this uninstaller where it lies, beside the app; one that
  ; the person starts runs from a temporary folder.
  ${If} $UpdateMode <> 1
  ${AndIfNot} ${FileExists} "$EXEDIR\tether.exe"
    InitPluginsDir
    CopyFiles /SILENT "$INSTDIR\tether.exe" "$PLUGINSDIR\tether-gone.exe"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} ${FileExists} "$PLUGINSDIR\tether-gone.exe"
    nsExec::Exec '"$PLUGINSDIR\tether-gone.exe" --gone'
    Pop $0
    ; The copies of files from other machines lay in here.
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
