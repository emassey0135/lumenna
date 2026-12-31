;;; lumenna-settings.el --- Lumenna's settings, devices, sync and data -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0

;;; Commentary:

;; The settings core keeps, paired devices and syncing, pairing by comparing
;; three words, and backups, export and import.  Settings and the devices are
;; screens of the app's, and pairing is its; a backup, an export and an import
;; are the store's own operations, on files Emacs names.

;;; Code:

(require 'lumenna)

;;;; Settings

(define-derived-mode lumenna-settings-mode lumenna-list-mode "Lumenna Settings"
  "Settings, one per line.  RET changes one.
The first line opens Devices and sync.  Those that sync to every device
come first, then this device's own, then what the pages say and what is
done from them, a line each, which RET does, asking first what it asks.

\\{lumenna-settings-mode-map}"
  (lumenna--mode-name '(command "settings"))
  (setq-local lumenna--draw #'lumenna--setting-rows)
  (setq-local lumenna--activate #'lumenna--change-setting))

(defun lumenna--setting-rows ()
  "Devices and sync, then every setting, shared ones first."
  (let* ((view (plist-get lumenna--view :settings))
         ;; Only what the app's pages list here: not `clock', since Emacs follows
         ;; `display-time-24hr-format' and has told the app so.
         (listed (mapcan (lambda (page) (append (plist-get page :keys) nil)) (append (plist-get view :pages) nil)))
         (settings (seq-filter (lambda (s) (member (plist-get (plist-get s :setting) :key) listed))
                               (append (plist-get view :settings) nil)))
         (shared (seq-filter (lambda (s) (lumenna--true (plist-get (plist-get s :setting) :syncs))) settings))
         (own (seq-remove (lambda (s) (lumenna--true (plist-get (plist-get s :setting) :syncs))) settings))
         (status (plist-get (plist-get lumenna--view :devices) :status)))
    (setq-local lumenna--empty nil)
    (cons (lumenna-word '(command "settings"))
          ;; Devices and sync first, as every app's settings have it.
          (cons (list :key "devices" :title (lumenna-word '(command "devices"))
                      :text (lumenna--heading (lumenna-word '(command "devices")) status))
                (append
                 (mapcar (lambda (shown)
                           (let ((setting (plist-get shown :setting)))
                             (list :key (plist-get setting :key) :setting setting :problem (plist-get shown :problem)
                                   :text (plist-get shown :line))))
                         (append shared own))
                 (mapcan #'lumenna--page-rows (append (plist-get view :pages) nil)))))))

(defun lumenna--page-rows (page)
  "What PAGE says and offers: its lines, a button each, then the captions.
The lines are the accounts' and the hooks', since Home has About's.  Each button is a
line of its own, its action the row's, handed back as Settings'.  A line to
read is quiet, which a voice still reads, as the empty list's words are."
  (let* ((id (plist-get page :id))
         (offered (append (plist-get page :offered) nil))
         (quiet (lambda (key text)
                  (list :key (format "%s/%s" id key) :role "caption" :text text :face 'lumenna-quiet))))
    (when offered
      (append
       (seq-map-indexed (lambda (line at) (funcall quiet at line)) (append (plist-get page :lines) nil))
       (mapcar (lambda (offered)
                 (list :key (format "%s/%s" id (plist-get offered :title)) :role "button" :on "Settings"
                       :text (plist-get offered :title) :action offered :actions (vector offered)))
               offered)
       (let ((caption (or (plist-get page :offered_caption)
                          ;; A page with nothing else to it says its own of them.
                          (and (seq-empty-p (plist-get page :buttons)) (plist-get page :caption)))))
         (unless (member caption '(nil ""))
           (list (funcall quiet "caption" caption))))))))

;;;###autoload
(defun lumenna-settings ()
  "Show Lumenna's settings."
  (interactive)
  ;; Connected already, the daemon may have been installed or removed since: asked
  ;; again, its line follows when `lum' answers.
  (when (and lumenna--connection (jsonrpc-running-p lumenna--connection))
    (lumenna--offer-daemon))
  (lumenna--show-screen (lumenna--buffer-name (lumenna-word '(command "settings"))) #'lumenna-settings-mode
                        (list (list :Settings "Open") (list :Devices "Show"))))

(defun lumenna--change-setting (row)
  "Change the setting in ROW; the Devices and sync line opens its own buffer.
A button does its action, which the app asks about first."
  (cond ((equal (plist-get row :key) "devices") (lumenna-devices))
        ((plist-get row :action) (lumenna-act (plist-get row :action) row))
        ((equal (plist-get row :role) "caption") (lumenna--refusal :nothing_to_do))
        (t (lumenna--change-setting-value row))))

(defun lumenna--set (key value)
  "Apply VALUE to the setting KEY, the app's way, and wait for it."
  (lumenna-send (list :Settings (list :Set (list :key key :value value))))
  (lumenna--follow))

(defun lumenna--setting-problem (key)
  "Why the line last applied to setting KEY was refused, if it was."
  (plist-get (seq-find (lambda (s) (equal (plist-get (plist-get s :setting) :key) key))
                       (append (plist-get (plist-get lumenna--view :settings) :settings) nil))
             :problem))

(defun lumenna--change-setting-value (row)
  "Ask for and set a new value for the setting in ROW.
As the setting describes itself: a toggle or a choice is chosen from its
options; a folder is read as a file name; anything else is typed, and the
core reads and checks it, asking again with why when it refuses."
  (let* ((setting (plist-get row :setting))
         (key (plist-get setting :key))
         (now (plist-get setting :value))
         (options (mapcar (lambda (o) (cons (plist-get o :title) (plist-get o :id)))
                          (append (plist-get setting :options) nil)))
         (prompt (lumenna--prompt (plist-get setting :hint) (plist-get setting :title))))
    (cond (options
           (let ((value (cdr (assoc (completing-read (lumenna--with-default prompt (car (rassoc now options)))
                                                     options nil t nil nil (car (rassoc now options)))
                                    options))))
             (unless (equal value now) (lumenna--set key value))))
          ((equal (plist-get setting :kind) "folder")
           (let ((value (expand-file-name (read-directory-name prompt now))))
             (unless (equal value now) (lumenna--set key value))))
          (t
           ;; Applied when entered, never as it is typed; refused, asked again with why
           ;; and the line as it was typed.
           (let ((typed now) wrong done)
             (while (not done)
               (let ((value (read-string (if wrong (lumenna--prompt wrong prompt) prompt) typed)))
                 (if (equal value now)
                     (setq done t)
                   (lumenna--set key value)
                   (if-let* ((problem (lumenna--setting-problem key)))
                       (setq wrong problem typed value)
                     (setq done t))))))))))

;;;; Sync in the background

;; Emacs is not open all the time, so what keeps this device in sync while it
;; is closed is `lum''s sync daemon.  Whether it is installed is the app's
;; setting, in the core's words, among this device's own; installing or
;; removing it is this client's, with `lum daemon', and the app says how it
;; went.

(defvar lumenna--daemon-program nil
  "The program run as `lum daemon', or nil for `lumenna-lum-program'.
Tests stand one in, so that no real service is installed.")

(defvar lumenna--daemon-changes 0
  "How many times the daemon was installed or removed: a status asked before
the last change is not told the app, which would take it for the answer.")

(defun lumenna--daemon (verb then)
  "Run `lum daemon VERB' in the background, then call THEN with what it found.
THEN is called with `lum''s response as a plist and nil, or with nil and why
it failed, in `lum''s words."
  (if-let* ((program (executable-find (or lumenna--daemon-program lumenna-lum-program))))
    (let* ((out (generate-new-buffer " *lumenna daemon*"))
           (err (generate-new-buffer " *lumenna daemon stderr*"))
           ;; A pipe of its own, whose sentinel writes nothing: the default one
           ;; adds "Process ... finished" to what `lum' said.
           (stderr (make-pipe-process :name "lumenna-daemon stderr" :buffer err
                                      :sentinel #'ignore :noquery t)))
      (make-process
       :name "lumenna-daemon"
       :command (append (list program "--json")
                        (and lumenna-profile (list "--profile" (expand-file-name lumenna-profile)))
                        (list "daemon" verb))
       :buffer out
       :stderr stderr
       :connection-type 'pipe
       :coding 'utf-8-emacs-unix
       :noquery t
       :sentinel
       (lambda (process _event)
         (unless (process-live-p process)
           ;; What it wrote to stderr can still be on its way.
           (let ((deadline (+ (float-time) 2)))
             (while (and (process-live-p stderr) (< (float-time) deadline))
               (accept-process-output stderr 0.05)))
           (delete-process stderr)
           (let ((ok (zerop (process-exit-status process)))
                 (why (string-remove-prefix "lum: " (string-trim (with-current-buffer err (buffer-string)))))
                 (response (with-current-buffer out
                             (goto-char (point-min))
                             (ignore-errors
                               (json-parse-buffer :object-type 'plist :null-object nil :false-object :json-false)))))
             (kill-buffer out)
             (kill-buffer err)
             (if ok (funcall then response nil) (funcall then nil why)))))))
    (funcall then nil (format (lumenna-word :cannot_find) (or lumenna--daemon-program lumenna-lum-program)))))

(defun lumenna--offer-daemon (&optional screen answering)
  "Tell the app whether the sync daemon is installed, once `lum' has said.
SCREEN is the screen told, 0 by default.  ANSWERING is set when this answers
the app's asking, which is then told why when `lum' cannot say."
  (let ((changes lumenna--daemon-changes))
    (lumenna--daemon
     "status"
     (lambda (response why)
       (let ((service (plist-get response :service)))
         (when (and lumenna--connection (jsonrpc-running-p lumenna--connection)
                    (or answering (= changes lumenna--daemon-changes)))
           (cond (service
                  (lumenna-send (list :Background (list :Offered (list :kind "sync_daemon"
                                                                       :on (plist-get service :installed))))
                                (or screen 0)))
                 (answering
                  (lumenna-send (list :Background (list :Failed (list :reason (or why "")))) screen)))))))))

(defun lumenna--daemon-turned (turn)
  "Install or remove the sync daemon if TURN asks, and tell the app how it went."
  (when-let* ((wanted (plist-get turn :background)))
    (let ((screen (plist-get turn :screen)))
      (cl-incf lumenna--daemon-changes)
      ;; Run once the process filter has returned, as everything a turn sets off is.
      (run-at-time
       0 nil #'lumenna--daemon (if (eq wanted t) "install" "uninstall")
       (lambda (_response why)
         (if why
             (lumenna-send (list :Background (list :Failed (list :reason why))) screen)
           (lumenna--offer-daemon screen t)))))))

(add-hook 'lumenna-connected-hook #'lumenna--offer-daemon)
(add-hook 'lumenna-turned-functions #'lumenna--daemon-turned)

;;;; Devices and syncing

(define-derived-mode lumenna-devices-mode lumenna-list-mode "Lumenna Devices"
  "Paired devices and how syncing with each last went.  RET renames one.

\\{lumenna-devices-mode-map}"
  (lumenna--mode-name '(word :settings :devices))
  (setq-local lumenna--held :devices_held)
  (setq-local lumenna--draw #'lumenna--device-rows)
  ;; The core's Enter (`open'): a device renamed.
  (setq-local lumenna--activate (lambda (_row) (lumenna-press "open"))))

(defun lumenna--device-rows ()
  "How syncing goes, then each paired device in the app's words."
  (let* ((devices (plist-get lumenna--view :devices))
         (list (plist-get devices :list))
         (shown (append (plist-get list :devices) nil))
         (lines (append (plist-get lumenna--lines :devices) nil)))
    ;; With no devices, the line under the heading says so, in the device list's words.
    (setq-local lumenna--empty (plist-get list :empty))
    (cons (lumenna--heading (if shown (plist-get devices :status) (lumenna-word '(command "devices")))
                            (plist-get (plist-get devices :pairing) :problem))
          (cl-mapcar (lambda (device line)
                       (list :key (plist-get device :node_id) :text (plist-get line :text)
                             :device device :actions (plist-get device :offered)))
                     shown lines))))

;;;###autoload
(defun lumenna-devices ()
  "Show the paired devices, and how syncing with each is going."
  (interactive)
  (lumenna--show-screen (lumenna--devices-buffer) #'lumenna-devices-mode (list (list :Devices "Show"))))

(defun lumenna--devices-buffer ()
  "The Devices buffer's name."
  (lumenna--buffer-name (lumenna-words :settings :devices)))

(defmacro lumenna--on-devices (&rest body)
  "Run BODY in the Devices buffer, opened if it is not."
  (declare (indent 0))
  `(with-current-buffer (or (get-buffer (lumenna--devices-buffer))
                            (save-window-excursion (lumenna-devices)))
     ,@body))

;;;###autoload
(defun lumenna-sync-now ()
  "Sync with every paired device now."
  (interactive)
  (lumenna--on-devices
    (lumenna-send (list :Devices "SyncNow"))
    (lumenna--follow)))

;;;; Pairing

(defun lumenna--pairing-words ()
  "Pairing's sentences and buttons, the core's, as the Devices page has them."
  (lumenna--on-devices (plist-get (plist-get lumenna--view :devices) :words)))

(defun lumenna--pairing ()
  "The pairing this buffer's screen shows, if one is open."
  (plist-get (plist-get lumenna--view :devices) :pairing))

(defun lumenna--pair (event)
  "Send EVENT, something done while pairing."
  (lumenna-send (list :Devices (list :Pair event)))
  (lumenna--follow t))

(defun lumenna--read-code ()
  "The other device's code, as typed or yanked into the minibuffer.
Nothing is taken from the kill ring unasked, as in every other client."
  (let* ((words (lumenna--pairing-words))
         (typed (string-trim (read-string (lumenna--prompt "" (plist-get words :their_code))))))
    (if (string-empty-p typed)
        (user-error "%s" (string-remove-suffix "." (plist-get words :need_code)))
      typed)))

;;;###autoload
(defun lumenna-pair (&optional code)
  "Pair this device with another of yours.
On one network, do this on both: they look for each other there.  Otherwise
use \\[lumenna-pair-wait] on one, and give this the CODE it shows on the other;
with a prefix argument, this asks for it.  Both show three words; say yes only
if they are the same on both.  Whatever pairing this device had begun, looking
or waiting, is given up for this one, and killing the Devices buffer gives up
either."
  (interactive (list (and current-prefix-arg (lumenna--read-code))))
  (when code (lumenna--pair-by (list :Code code)))
  (lumenna--pair-by (if code "Join" "Find")))

;;;###autoload
(defun lumenna-pair-wait ()
  "Show a code here, and wait for the device it is given to.
For devices on different networks.  Type the code where the other device asks
for it: in another Emacs, \\[lumenna-pair] with a prefix argument."
  (interactive)
  (lumenna--pair-by "Wait"))

(defun lumenna--pair-by (event)
  "Send EVENT, a way to pair or its code, opening pairing if it is not."
  (lumenna--on-devices
    (unless (lumenna--pairing) (lumenna--pair (list :Open (system-name))))
    (lumenna--pair event)))

(defun lumenna-pair-copy-code ()
  "Copy the code this device shows while it waits, to paste on the other device.
Only when asked: the clipboard is the person's own."
  (interactive)
  (lumenna--on-devices
    (let ((code (plist-get (lumenna--pairing) :mine)))
      (unless code (lumenna--refusal :no_code))
      (kill-new code)
      (message "%s" (string-remove-suffix "." (plist-get (lumenna--pairing-words) :copied))))))

(defun lumenna-pair-cancel ()
  "Give up the pairing under way."
  (interactive)
  (lumenna--on-devices
    (unless (lumenna--pairing) (lumenna--refusal :no_pairing))
    (lumenna--pair "Cancel")))

(defvar lumenna--words-asked nil
  "The question about words last seen, as (SCREEN . NUMBER), while it stands.
A turn that shows it again does not ask it twice.")

(defvar lumenna--words-open nil
  "The question about words open in the minibuffer, as (SCREEN . NUMBER).")

(defvar lumenna--code-shown nil
  "The code last shown, said once.")

(defun lumenna--pairing-turned (turn)
  "Say this device's code once it shows one, and ask whether the words match once
they come: a pairing's steps arrive by themselves, in TURN.  Each question has
a number of its own, and one that no longer stands closes."
  (let* ((devices (plist-get (plist-get turn :view) :devices))
         (pairing (plist-get devices :pairing))
         (screen (plist-get turn :screen)))
    (when-let* ((code (plist-get pairing :mine)))
      (unless (equal code lumenna--code-shown)
        (setq lumenna--code-shown code)
        (message "%s %s" (plist-get (plist-get devices :words) :waiting) (plist-get pairing :mine_line))))
    (let ((asked (lumenna--words-of screen pairing)))
      (cond ((equal asked lumenna--words-asked))
            ((or asked (equal screen (car lumenna--words-asked)))
             (setq lumenna--words-asked asked)
             ;; Closed, and asked, after the process filter has returned: a question
             ;; from inside it would hold up every other message.
             (when lumenna--words-open
               (run-at-time 0 nil #'lumenna--close-words lumenna--words-open))
             (when asked
               (run-at-time 0 nil #'lumenna--when-minibuffer-free #'lumenna--ask-words asked
                            (lumenna--prompt (plist-get pairing :matching)
                                             (plist-get (plist-get devices :words) :match_title)))))))))

(add-hook 'lumenna-turned-functions #'lumenna--pairing-turned)

(defun lumenna--words-of (screen pairing)
  "The question about words PAIRING on SCREEN asks, as (SCREEN . NUMBER), if any."
  (and (plist-get pairing :words) (cons screen (plist-get pairing :number))))

(defun lumenna--close-words (asked)
  "Close the question ASKED if it is the one open: the app says why it went."
  (when (equal asked lumenna--words-open)
    (throw 'lumenna--words-gone nil)))

(defun lumenna--ask-words (asked prompt)
  "Ask PROMPT, whether the words of question ASKED match the other device's.
The answer names the question.  Let go with \\[keyboard-quit], the pairing is
given up, so the other device is told rather than left waiting; a question
taken back, before it is asked or while it is, answers nothing."
  (when-let* (((equal asked lumenna--words-asked))
              (answer (catch 'lumenna--words-gone
                        (let ((lumenna--words-open asked))
                          (condition-case nil
                              (list :Answer (list :number (cdr asked)
                                                  :matched (if (yes-or-no-p prompt) t :json-false)))
                            (quit "Cancel"))))))
    (lumenna-send (list :Devices (list :Pair answer)) (car asked))))

;;;; Backups, export and import

(defun lumenna-back-up-now ()
  "Back up the whole store now, history included."
  (interactive)
  (lumenna-say (lumenna-call "backup")))

(defun lumenna-restore-backup (file)
  "Merge backup FILE into the store.  Nothing here is lost; it only adds."
  (interactive (list (read-file-name (lumenna--prompt (lumenna-words :files :restore)) nil nil t)))
  (lumenna-say (lumenna-call "restore" :file (expand-file-name file)))
  (lumenna--tick))

(defun lumenna-export ()
  "Write the current state to a file: nothing from the trash, no history.
Which exports there are, and what each is called, are the app's; it makes
the file, and where to keep it is asked."
  (interactive)
  (let* ((choices (mapcar (lambda (choice) (cons (plist-get choice :label) (plist-get choice :format)))
                          (append (plist-get (plist-get lumenna--view :settings) :exports) nil)))
         (format (or (cdr (assoc (completing-read (lumenna--prompt (lumenna-words :files :export)) choices nil t) choices))
                     (lumenna--refusal :nothing_done))))
    (lumenna-send (list :Settings (list :Export format)))
    (lumenna--follow)))

(defun lumenna-import (file)
  "Read FILE into the store: an export, a backup, or what another app exported.
Nothing is removed.  What has to be said of a CSV first is asked."
  (interactive (list (read-file-name (lumenna--prompt (lumenna-words :files :import)) nil nil t)))
  (lumenna-call "app.import" :screen (or lumenna--screen 0) :file (expand-file-name file))
  (lumenna--follow))

;;;; Menus

(lumenna-define-keys lumenna-settings-mode
  (:setting_at_point
   ("RET" :change_it lumenna-activate))
  ((word :settings :devices)
   ("d" (command "devices") lumenna-devices))
  (:data
   ("b" (command "back-up") lumenna-back-up-now)
   ("R" (command "restore-backup") lumenna-restore-backup)
   ("E" (word :files :export) lumenna-export)
   ("I" :import_any lumenna-import)))

(lumenna-define-keys lumenna-devices-mode
  (:device_at_point
   ("r" (kinds "rename") lumenna-act-rename)
   ("d" (kinds "unpair") lumenna-act-delete))
  (:syncing
   ("s" (command "sync-now") lumenna-sync-now)
   ("P" :pair_a_device lumenna-pair)
   ("W" :wait_with_code lumenna-pair-wait)
   ("w" :copy_code lumenna-pair-copy-code)
   ("c" :cancel_pairing lumenna-pair-cancel)))

(provide 'lumenna-settings)

;;; lumenna-settings.el ends here
