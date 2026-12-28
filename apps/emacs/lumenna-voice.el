;;; lumenna-voice.el --- Lumenna's faces as voices, and its sounds, for Emacspeak -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0

;;; Commentary:

;; Two things for speech systems that read faces and play sounds.
;;
;; Faces to voices: done tasks in a lighter voice, overdue ones in a livelier
;; one, headings bolder.  `voice-setup-add-map' is the same function in
;; Emacspeak and Emacsvox, so this one map serves both; every state is also
;; said in words, so nothing depends on hearing the voice change.
;;
;; Sounds, for Emacspeak: completing, deleting, starting and stopping a timer.
;; Under Emacsvox the sounds come from `lumenna-emacsvox' instead, through its
;; aural rules, which a person can change -- so they are not played here too.

;;; Code:

(require 'lumenna)

(defconst lumenna-voice-map
  '((lumenna-heading voice-bolden)
    (lumenna-done voice-lighten)
    (lumenna-overdue voice-animate)
    (lumenna-quiet voice-smoothen)
    (lumenna-now voice-bolden)
    (lumenna-running voice-animate)
    (lumenna-priority-1 voice-bolden-and-animate)
    (lumenna-priority-2 voice-bolden)
    (lumenna-priority-3 voice-brighten))
  "Lumenna's faces, and the voice each is read in.")

(declare-function voice-setup-add-map "voice-setup" (fv-alist &optional origin))

(with-eval-after-load 'voice-setup
  (voice-setup-add-map lumenna-voice-map))

(defconst lumenna-voice-events
  (mapcar
   (pcase-lambda (`(,action ,role ,event ,cue)) (list action :role role :event event :cue cue))
   '(("task/mark_done" lumenna-task lumenna-task-completed task-done)
     ("task/delete" lumenna-task lumenna-deleted delete-object)
     ("task/delete_for_good" lumenna-task lumenna-deleted delete-object)
     ("task/erase_permanently" lumenna-task lumenna-deleted delete-object)
     ;; What it erases is tasks: the trash and everything ever deleted.
     ("store/erase_everything_deleted" lumenna-task lumenna-deleted delete-object)
     ("block/delete" lumenna-block lumenna-deleted delete-object)
     ("series/delete" lumenna-block lumenna-deleted delete-object)
     ("sitting/unassign" lumenna-sitting lumenna-deleted delete-object)
     ("sitting/start_timer" lumenna-sitting lumenna-timer-started open-object)
     ("sitting/resume_timer" lumenna-sitting lumenna-timer-started open-object)
     ("sitting/stop_timer" lumenna-sitting lumenna-timer-stopped close-object)
     ("reminder/due" lumenna-reminder lumenna-reminder-due alarm)))
  "Each change with a sound, by the action that made it (SUBJECT/KIND).
Its `:cue' is the sound, which Emacspeak plays; `:role' and `:event' are what
it was in the terms of `lumenna-emacsvox', whose rules play the same one.")

(defun lumenna-voice--sound (event _result)
  "Play EVENT's sound in Emacspeak, if there is one and Emacsvox is not doing it."
  (when-let* ((icon (plist-get (cdr (assoc event lumenna-voice-events)) :cue)))
    (when (and (fboundp 'emacspeak-auditory-icon) (not (featurep 'lumenna-emacsvox)))
      (funcall 'emacspeak-auditory-icon icon))))

(add-hook 'lumenna-changed-functions #'lumenna-voice--sound)

(provide 'lumenna-voice)

;;; lumenna-voice.el ends here
