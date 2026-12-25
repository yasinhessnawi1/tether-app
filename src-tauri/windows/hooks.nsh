; The app puts itself on the PATH; its uninstaller takes it off again. The app does it, because
; the texts of an installer are too short for a long PATH.
!macro NSIS_HOOK_PREUNINSTALL
  ; The box "Delete the application data" says nothing of this, so it is said here. Not in a silent
  ; run, and not when a newer version is put in the place of this one (see below).
  ${If} $UpdateMode <> 1
  ${AndIfNot} ${FileExists} "$EXEDIR\tether.exe"
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "This ends every session and terminal that runs in Tether, also one that is at work. It removes the pairings with your other machines and Tether's settings, even when $\"Delete the application data$\" is not ticked. Claude accounts that were signed in here through Tether stay signed in.$\r$\n$\r$\nTo put a newer version in the place of this one, press Cancel and start its setup. It keeps everything." /SD IDOK IDOK tether_goes
      Abort
    tether_goes:
  ${EndIf}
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
    ; What updates moved away. A session ran on from it, and none does any more.
    Delete "$INSTDIR\.tether.old-*"
    Delete "$INSTDIR\tether.old"
    Delete "$INSTDIR\tether.new"
    Delete "$INSTDIR\.tether.new"
    ; The copies of files from other machines lay in here.
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
