;;; lumenna-test.el --- Lumenna's Emacs client against a real lum rpc -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0

;;; Commentary:

;; Each test drives the client as a person would -- opens a list, moves to a
;; line, presses a command's key -- against a real `lum rpc' on a scratch
;; profile, then asks the store whether it happened.  What a person types in
;; the minibuffer is supplied by binding the reading functions.
;;
;;   emacs --batch -Q -L apps/emacs -l apps/emacs/test/lumenna-test.el \
;;     -f ert-run-tests-batch-and-exit
;;
;; LUM names the binary; otherwise target/debug/lum in this checkout is used.

;;; Code:

(require 'ert)
(require 'lumenna)

;; Answering the minibuffer means replacing built-in functions for a moment, for
;; which native compilation would build a trampoline each; not needed here, and
;; some builds' native compilers are broken.
(setq native-comp-enable-subr-trampolines nil)

(defvar lumenna-test--root
  (expand-file-name "../../.." (file-name-directory (or load-file-name buffer-file-name))))

(defun lumenna-test--lum ()
  (or (getenv "LUM") (expand-file-name "target/debug/lum" lumenna-test--root)))

(defmacro lumenna-test--with-store (&rest body)
  "Run BODY against a fresh store, with its own `lum rpc'."
  (declare (indent 0))
  `(let* ((profile (make-temp-file "lumenna-test" t))
          (lumenna-profile profile)
          (lumenna-lum-program (lumenna-test--lum))
          (process-environment (cons (concat "LUMENNA_BACKUP_DIR=" profile "/backups") process-environment))
          (lumenna--connection nil)
          (lumenna-reminders-start-automatically nil)
          (lumenna-announce-function #'ignore))
     (skip-unless (file-executable-p lumenna-lum-program))
     (unwind-protect
         (progn ,@body)
       (lumenna-disconnect)
       (dolist (buffer (buffer-list))
         (when (string-prefix-p "*Lumenna" (buffer-name buffer)) (kill-buffer buffer)))
       (delete-directory profile t))))

(defmacro lumenna-test--answering (answers &rest body)
  "Run BODY with each minibuffer question answered from ANSWERS, in order."
  (declare (indent 1))
  `(let ((queue (list ,@answers)))
     (cl-letf (((symbol-function 'read-string) (lambda (&rest _) (pop queue)))
               ((symbol-function 'read-from-minibuffer) (lambda (&rest _) (pop queue)))
               ((symbol-function 'completing-read) (lambda (&rest _) (pop queue)))
               ((symbol-function 'completing-read-multiple) (lambda (&rest _) (pop queue)))
               ((symbol-function 'read-number) (lambda (&rest _) (pop queue)))
               ((symbol-function 'yes-or-no-p) (lambda (&rest _) (pop queue)))
               ((symbol-function 'y-or-n-p) (lambda (&rest _) (pop queue))))
       ,@body
       (should (null queue)))))

(defun lumenna-test--seed (method &rest params)
  "Change the store with METHOD and PARAMS, as another client would, and wait
until the app has taken it in."
  (prog1 (apply #'lumenna-call method params)
    (lumenna--tick)
    (lumenna--settle)))

(defun lumenna-test--places (title)
  "The places called TITLE, as the app names them, in the sidebar's order."
  (delq nil (mapcar (lambda (entry) (and (equal (plist-get entry :title) title) (plist-get (plist-get entry :kind) :Place)))
                    (append (plist-get (buffer-local-value 'lumenna--view (lumenna--home-buffer)) :sidebar) nil))))

(defun lumenna-test--place (title)
  "The one place called TITLE, as the app names it."
  (car (lumenna-test--places title)))

(defun lumenna-test--twin (name)
  "Make a second project called NAME, as another device making its own would.
NAME's project is there already; its export is taken in again under an
identifier of its own."
  (let* ((exported (plist-get (lumenna-call "export" :format "json") :content))
         (id (and (string-match (format "\"id\": *\"\\([^\"]+\\)\",[^{}]*\"name\": *\"%s\"" name) exported) (match-string 1 exported)))
         (file (expand-file-name "twin.json" lumenna-profile)))
    (with-temp-file file
      (insert (string-replace id "0190a000-0000-7000-8000-000000000001" exported)))
    (lumenna-test--seed "import" :file file)))

(defun lumenna-test--goto (text)
  "Point on the line containing TEXT."
  (goto-char (point-min))
  (should (search-forward text nil t))
  (beginning-of-line))

(defun lumenna-test--titles (&optional query)
  (mapcar (lambda (row) (plist-get row :title))
          (append (plist-get (if query (lumenna-call "task.list" :query query) (lumenna-call "task.list")) :rows) nil)))

(defun lumenna-test--act-named (title)
  "Do the action called TITLE on the row at point, as `.' would choose it."
  (lumenna-act (or (seq-find (lambda (a) (equal (plist-get a :title) title)) (lumenna-actions))
                   (ert-fail (format "no %s here" title)))
               (lumenna--row-here)))

(defun lumenna-test--line ()
  (buffer-substring-no-properties (line-beginning-position) (line-end-position)))

;;;; Reminders

(defun lumenna-test--deliver ()
  "Ask what came due, as the timer does, and wait for the answer and the app's look."
  (lumenna-reminders-deliver)
  (while lumenna-reminders--asking (accept-process-output nil 0.05))
  (lumenna--settle))

(defun lumenna-test--due ()
  "What the app lists as due."
  (append (plist-get (buffer-local-value 'lumenna--view (lumenna--home-buffer)) :due) nil))

(defmacro lumenna-test--reminding (&rest body)
  "Run BODY against a fresh store in UTC, delivering at `now', a variable BODY sets.
`said' collects what was announced and `shown' each desktop notification."
  (declare (indent 0))
  `(let ((process-environment (cons "TZ=UTC" process-environment)))
     (lumenna-test--with-store
       (let* ((now "2030-01-15T08:50:00Z")
              (lumenna-reminders--now (lambda () now))
              said shown)
         (cl-letf (((symbol-function 'lumenna-reminders--desktop-p) (lambda () t))
                   ((symbol-function 'notifications-notify) (lambda (&rest params) (push params shown) 1)))
           (let ((lumenna-announce-function (lambda (announcement _notices) (push announcement said))))
             ,@body))))))

(ert-deftest lumenna-a-reminder-is-said-once-shown-with-the-cores-buttons-and-dismissed ()
  (lumenna-test--reminding
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (setq said nil)
    (lumenna-test--deliver)
    (should-not said)
    (setq now "2030-01-15T08:55:30Z")
    (lumenna-test--deliver)
    (should (equal said '("Deep work starts in 5 minutes — nothing assigned yet")))
    (let ((notification (car shown)))
      (should (= (length shown) 1))
      (should (equal (plist-get notification :title) "Deep work"))
      (should (equal (plist-get notification :actions)
                     '("dismiss" "Dismiss" "snooze" "Snooze 10 Minutes" "default" "Deep work")))
      (setq now "2030-01-15T08:56:00Z")
      (lumenna-test--deliver)
      (should (= (length said) 1))
      (funcall (plist-get notification :on-action) 1 "dismiss"))
    (should (equal (car said) "Dismissed"))
    (should-not (lumenna-test--due))
    (should-not (append (plist-get (lumenna-call "reminder.due" :since "2030-01-15T08:50:00Z"
                                                 :now "2030-01-15T08:59:00Z")
                                   :due)
                        nil))))

(ert-deftest lumenna-while-another-process-gives-reminders-emacs-asks-every-five-seconds-silently ()
  (lumenna-test--reminding
    (let (other
          (lumenna-reminders-mode t)
          (lumenna-reminders--every lumenna-reminders-interval)
          (lumenna-reminders--timer nil))
      (unwind-protect
          (progn
            ;; Another connection takes the right first.
            (let ((lumenna--connection nil))
              (lumenna-call "reminder.deliver" :now "2030-01-15T08:40:00Z")
              (setq other lumenna--connection))
            (setq said nil)
            (lumenna-test--deliver)
            (should (= lumenna-reminders--every 5))
            (should-not said)
            (jsonrpc-shutdown other)
            (sleep-for 0.3)
            (lumenna-test--deliver)
            (should (= lumenna-reminders--every 20)))
        (when lumenna-reminders--timer (cancel-timer lumenna-reminders--timer))
        (when other (ignore-errors (jsonrpc-shutdown other)))))))

(ert-deftest lumenna-what-came-while-nothing-ran-is-one-summary-dismissed-from-the-due-list ()
  (lumenna-test--reminding
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--deliver)
    (setq now "2030-01-15T09:30:00Z" said nil)
    (lumenna-test--deliver)
    (should (equal said '("1 reminder missed: Deep work started.")))
    (should (equal (plist-get (car shown) :actions) '("dismiss" "Dismiss")))
    (lumenna-reminders-due)
    (lumenna-test--goto "1 reminder missed")
    (lumenna-reminders-dismiss)
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "Reminders Due"))
    (forward-line 1)
    (should (equal (lumenna-test--line) "Nothing has come due."))))

(ert-deftest lumenna-a-summary-of-what-was-missed-is-not-snoozed-in-the-apps-words ()
  (lumenna-test--reminding
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--deliver)
    (setq now "2030-01-15T09:30:00Z")
    (lumenna-test--deliver)
    (lumenna-reminders-due)
    (lumenna-test--goto "1 reminder missed")
    (should (equal (cadr (should-error (lumenna-reminders-snooze) :type 'user-error))
                   "What was missed can be dismissed, not snoozed."))
    (should (= (length (lumenna-test--due)) 1))))

(ert-deftest lumenna-a-reminder-dismissed-elsewhere-leaves-the-due-list ()
  (lumenna-test--reminding
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--deliver)
    (setq now "2030-01-15T08:55:30Z")
    (lumenna-test--deliver)
    (lumenna-reminders-due)
    (lumenna-test--goto "Deep work starts in 5 minutes")
    (let ((firing (aref (plist-get (car (lumenna-test--due)) :firings) 0)))
      ;; Dismissed as another device would, through the store: the app learns it from the store.
      (lumenna-test--seed "reminder.dismiss" :key (plist-get firing :key) :occurrence (plist-get firing :occurrence)))
    (should-not (lumenna-test--due))
    (goto-char (point-min))
    (forward-line 1)
    (should (equal (lumenna-test--line) "Nothing has come due."))))

(ert-deftest lumenna-a-blocks-reminders-are-listed-added-by-a-phrase-and-removed ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "tomorrow")
    (lumenna-blocks)
    (lumenna-test--goto "Deep work")
    (lumenna-act-reminders)
    (should (equal (buffer-name) "*Lumenna: Reminders: Deep work*"))
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "1 reminder, the defaults"))
    (forward-line 1)
    (should (equal (lumenna-test--line) "5 minutes before it starts, a default"))
    ;; A default is refused by either key, saying where it is changed.
    (dolist (key '("RET" "e"))
      (let (said)
        (let ((lumenna-announce-function (lambda (text _) (setq said text))))
          (call-interactively (keymap-lookup (current-local-map) key)))
        (should (string-match-p "Settings" said))))
    (let ((answers '("when it feels right" "10m after end")) prompts)
      (cl-letf (((symbol-function 'read-string) (lambda (prompt &rest _) (push prompt prompts) (pop answers))))
        (lumenna-reminders-add))
      (should (= (length prompts) 2))
      (should (string-prefix-p "'when it feels right' is not a reminder" (car prompts))))
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "1 reminder"))
    ;; RET and e change when it goes off, from what it is set for.
    (dolist (change '(("10 minutes after it ends" "10m after end" "at end" "RET")
                      ("when it ends" "at end" "5m after end" "e")))
      (lumenna-test--goto (car change))
      (cl-letf (((symbol-function 'read-string)
                 (lambda (_prompt &optional initial &rest _)
                   (should (equal initial (nth 1 change)))
                   (nth 2 change))))
        (call-interactively (keymap-lookup (current-local-map) (nth 3 change)))))
    (lumenna-test--goto "5 minutes after it ends")
    (lumenna-act-delete)
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "1 reminder, the defaults"))))

(ert-deftest lumenna-a-tasks-priority-is-its-face-which-a-voice-reads ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "file taxes p1")
    (lumenna-test--seed "task.add" :text "water plants p3")
    (lumenna-test--seed "task.add" :text "someday")
    (lumenna-tasks)
    (dolist (case '(("file taxes" . lumenna-priority-1) ("water plants" . lumenna-priority-3) ("someday" . nil)))
      (lumenna-test--goto (car case))
      (should (eq (get-text-property (line-beginning-position) 'face) (cdr case))))
    (require 'lumenna-voice)
    (should (assq 'lumenna-priority-1 lumenna-voice-map))))

(ert-deftest lumenna-a-task-with-no-due-date-offers-reminders-at-a-moment ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "someday")
    (lumenna-tasks)
    (lumenna-test--goto "someday")
    (let* ((heard nil)
           (lumenna-announce-function (lambda (text _) (push text heard))))
      (lumenna-act-reminders)
      (should (equal (buffer-name) "*Lumenna: Reminders: someday*"))
      (should (seq-some (lambda (said) (string-match-p "a moment of its own" said)) heard)))))

(ert-deftest lumenna-a-default-reminder-the-core-refuses-is-asked-again-with-its-sentence ()
  (lumenna-test--with-store
    (lumenna-settings)
    (lumenna-test--goto "Reminders for a block")
    (let ((answers '("at the end of time" "at end")) prompts)
      (cl-letf (((symbol-function 'read-string) (lambda (prompt initial &rest _) (push (cons prompt initial) prompts) (pop answers))))
        (lumenna-activate))
      (should (= (length prompts) 2))
      (should (string-match-p "not a reminder\\|not 'the" (car (car prompts))))
      (should (equal (cdr (car prompts)) "at the end of time")))
    (should (equal (plist-get (aref (plist-get (lumenna-call "config.get" :key "default-block-reminders") :settings) 0) :value)
                   "at end"))))

;;;; Tasks

(ert-deftest lumenna-a-weight-is-read-by-the-core-which-refuses-a-typo ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Work")
    (lumenna-projects)
    (lumenna-test--goto "Work")
    ;; Refused, the question is asked again with why, and what was typed.
    (let (prompts (answers (list "1,5" "1.5")))
      (cl-letf (((symbol-function 'read-string) (lambda (prompt &rest _) (push prompt prompts) (pop answers))))
        (lumenna-act-weight))
      (should (= (length prompts) 2))
      (should (string-match-p "1,5" (car prompts))))
    (lumenna-test--goto "Work")
    (should (string-match-p "1.5" (lumenna-test--line)))))

(ert-deftest lumenna-a-key-runs-only-what-the-row-offers ()
  (lumenna-test--with-store
    (lumenna-projects)
    (lumenna-test--goto "Inbox")
    ;; The Inbox keeps its name: the core offers no Rename, so the key refuses.
    (let ((refusal (should-error (lumenna-act-rename) :type 'user-error)))
      (should (equal (cadr refusal)
                     "The Inbox keeps its name and its place; only its order and weight change.")))
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _) (setq offered (mapcar #'car choices)) (car offered)))
                ((symbol-function 'read-string) (lambda (&rest _) "1")))
        (lumenna-act-at-point))
      (should (equal offered '("Weight" "New Section"))))))

(ert-deftest lumenna-a-project-with-a-space-is-quoted-by-the-core-in-its-list ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Home Office")
    (lumenna-test--seed "task.add" :text "file the receipts #\"Home Office\"")
    (lumenna-projects)
    (lumenna-test--goto "Home Office")
    (lumenna-activate)
    (should (equal (plist-get lumenna--view :quick_add) "#\"Home Office\" "))
    (should (equal (lumenna-test--titles "#\"Home Office\"") '("file the receipts")))
    (goto-char (point-min))
    (should (search-forward "file the receipts" nil t))))

(ert-deftest lumenna-a-pick-with-nothing-to-offer-says-the-cores-sentence ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "only one")
    (lumenna-tasks)
    (lumenna-test--goto "only one")
    (let (said)
      (let ((lumenna-announce-function (lambda (text _) (setq said text))))
        (lumenna-test--answering ()
          (lumenna-act-wait-for)))
      (should (equal said "There is no task it could wait for.")))))

(ert-deftest lumenna-a-task-due-at-a-time-says-it-in-emacss-clock-before-its-priority ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "call the bank tomorrow at 3pm p1")
    (let ((display-time-24hr-format t))
      (lumenna-tasks)
      (lumenna-test--goto "call the bank")
      (should (equal (lumenna-test--line) "call the bank, due tomorrow at 15:00, priority 1")))))

(ert-deftest lumenna-a-task-is-listed-in-words-completed-and-brought-back-with-undo ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "buy milk tomorrow")
    (lumenna-tasks)
    (lumenna-test--goto "buy milk")
    (should (string-match-p "\\`buy milk, due " (lumenna-test--line)))
    (lumenna-act-done)
    (should (equal (lumenna-test--titles) nil))
    (lumenna-undo)
    (should (equal (lumenna-test--titles) '("buy milk")))
    (should (string-prefix-p "buy milk" (lumenna-test--line)))))

(ert-deftest lumenna-quick-add-refuses-an-unknown-project-and-adds-otherwise ()
  (lumenna-test--with-store
    (lumenna-test--answering ("water the plants #Nowhere")
      (should-error (lumenna-add) :type 'user-error))
    (should (equal (lumenna-test--titles) nil))
    (lumenna-test--answering ("water the plants every monday p2")
      (lumenna-add))
    (should (equal (lumenna-test--titles) '("water the plants")))))

(ert-deftest lumenna-a-subtask-sits-under-its-task-a-level-deeper ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "paint the room")
    (lumenna-test--seed "task.add" :text "buy paint")
    (lumenna-tasks)
    (lumenna-test--goto "buy paint")
    (lumenna-test--answering ("paint the room, Inbox")
      (lumenna-act-make-subtask))
    (lumenna-test--goto "  buy paint")
    (should (equal (funcall outline-level) 3))
    (lumenna-test--goto "paint the room")
    (should (equal (funcall outline-level) 2))))

(ert-deftest lumenna-the-detail-buffer-changes-a-field-and-keeps-a-repetition ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants every monday")
    (lumenna-tasks)
    (lumenna-test--goto "water plants")
    (lumenna-activate)
    (should (derived-mode-p 'lumenna-task-mode))
    (lumenna-test--goto "Repeats: every monday")
    (lumenna-test--goto "Due:")
    (lumenna-test--answering ("2026-12-10")
      (lumenna-activate))
    (lumenna-test--goto "Due: 2026-12-10")
    (lumenna-test--goto "Repeats: every monday")
    (lumenna-test--goto "Labels:")
    (lumenna-test--answering ('("garden" "calls"))
      (lumenna-task-edit))
    (lumenna-test--goto "Labels: garden, calls")))

(ert-deftest lumenna-the-trash-restores-and-erases-asking-first ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "keep me")
    (lumenna-test--seed "task.add" :text "lose me")
    (lumenna-tasks)
    (lumenna-test--goto "keep me")
    (lumenna-act-delete)
    (lumenna-test--goto "lose me")
    (lumenna-act-delete)
    (lumenna-trash)
    (lumenna-test--goto "keep me")
    (lumenna-activate)
    (lumenna-test--goto "lose me")
    (lumenna-test--answering (t)
      (lumenna-act-delete))
    (should (equal (lumenna-test--titles) '("keep me")))
    (should (equal (lumenna-test--titles "deleted") nil))))

(ert-deftest lumenna-a-trashed-task-is-erased-permanently-only-by-name-and-its-delete-key-deletes-from-trash ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "kept in the trash")
    (lumenna-test--seed "task.add" :text "the secret")
    (lumenna-tasks)
    (lumenna-test--goto "kept in the trash")
    (lumenna-act-delete)
    (lumenna-test--goto "the secret")
    (lumenna-act-delete)
    (lumenna-trash)
    ;; d asks Delete from Trash's question, which undo can take back; turned down, nothing goes.
    (lumenna-test--goto "kept in the trash")
    (let (asked)
      (cl-letf (((symbol-function 'yes-or-no-p) (lambda (prompt) (setq asked prompt) nil)))
        (lumenna-act-delete))
      (should (string-prefix-p "Undo can bring it back" asked)))
    (should (equal (lumenna-test--titles "deleted") '("kept in the trash" "the secret")))
    ;; Erase Permanently is offered last, by name only, and says what it does first.
    (lumenna-test--goto "the secret")
    (let (offered asked said changed)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _) (setq offered (mapcar #'car choices)) "Erase Permanently"))
                ((symbol-function 'yes-or-no-p) (lambda (prompt) (setq asked prompt) t)))
        (let ((lumenna-announce-function (lambda (announcement _notices) (push announcement said)))
              (lumenna-changed-functions (list (lambda (event _) (push event changed)))))
          (lumenna-act-at-point)))
      (should (equal offered '("Restore" "Delete from Trash" "Erase Permanently")))
      (should (string-prefix-p "Permanently erase — rebuilds your database and re-syncs all devices" asked))
      (should (string-suffix-p "Erase the secret permanently? " asked))
      (should (member "Erased the secret permanently" said))
      (should (equal changed '("task/erase_permanently"))))
    (should (equal (lumenna-test--titles "deleted") '("kept in the trash")))
    ;; d is the core's delete key: here, Delete from Trash, its sound keyed on what the core ran.
    (lumenna-test--goto "kept in the trash")
    (let (changed)
      (cl-letf (((symbol-function 'yes-or-no-p) (lambda (_) t)))
        (let ((lumenna-changed-functions (list (lambda (event _) (push event changed)))))
          (lumenna-act-delete)))
      (should (equal changed '("task/delete_for_good"))))
    (should (equal (lumenna-test--titles "deleted") nil))))

(ert-deftest lumenna-settings-offer-erasing-everything-deleted-as-a-button-which-asks-first ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "the secret")
    (lumenna-tasks)
    (lumenna-test--goto "the secret")
    (lumenna-act-delete)
    (lumenna-settings)
    ;; A line of its own after the settings, named by the core's title.
    (lumenna-test--goto "Erase Everything Deleted")
    (should (equal (lumenna-test--line) "Erase Everything Deleted"))
    ;; The core's caption follows it, quiet but read.
    (forward-line 1)
    (should (equal (lumenna-test--line)
                   "Takes what was deleted out of the history every device keeps, so nothing can bring it back."))
    (should (eq (get-text-property (point) 'face) 'lumenna-quiet))
    (should-error (lumenna-activate) :type 'user-error)
    (forward-line -1)
    (should (equal (mapcar (lambda (a) (plist-get a :title)) (lumenna-actions)) '("Erase Everything Deleted")))
    ;; Turned down, nothing is erased.
    (cl-letf (((symbol-function 'yes-or-no-p) (lambda (_) nil)))
      (lumenna-activate))
    (should (equal (lumenna-test--titles "deleted") '("the secret")))
    (let (asked said changed)
      (cl-letf (((symbol-function 'yes-or-no-p) (lambda (prompt) (setq asked prompt) t)))
        (let ((lumenna-announce-function (lambda (announcement _notices) (push announcement said)))
              (lumenna-changed-functions (list (lambda (event _) (push event changed)))))
          (lumenna-activate)))
      (should (string-prefix-p "Permanently erase — rebuilds your database and re-syncs all devices" asked))
      (should (string-suffix-p "Erase everything deleted permanently? " asked))
      (should (member "Erased 1 task and the history of everything deleted" said))
      (should (equal changed '("store/erase_everything_deleted"))))
    (should (equal (lumenna-test--titles "deleted") nil))
    ;; Settings is still there to use, on the store begun again.
    (should (derived-mode-p 'lumenna-settings-mode))
    (lumenna-test--goto "Erase Everything Deleted")))

(ert-deftest lumenna-a-hook-set-up-in-settings-shows-what-it-says-and-functions-hear-what-happens ()
  (lumenna-test--with-store
    (let (said heard)
      (let ((lumenna-announce-function (lambda (announcement _notices) (push announcement said)))
            (lumenna-happened-functions (list (lambda (_) (error "One of the person's"))
                                              (lambda (event) (push event heard)))))
        (lumenna-settings)
        (lumenna-test--goto "Add a Hook")
        ;; When, only which, what it does, what it says.
        (lumenna-test--answering ("A task is added" "" "Show a notification" "New: {title}")
          (lumenna-activate))
        (lumenna-test--goto "When a task is added, show “New: {title}”.")
        (lumenna--tick)
        (should (equal lumenna--following '(t 10)))
        (lumenna-call "task.add" :text "Report")
        (with-timeout (20 (ert-fail (list "not heard of" said heard)))
          (while (not (and heard (member "New: Report" said))) (accept-process-output nil 0.1)))
        (let ((event (car heard)))
          (should (equal (plist-get event :event) "task-added"))
          (should (equal (plist-get (plist-get event :task) :title) "Report"))
          (should (equal (plist-get (plist-get event :facts) :title) "Report")))
        (should (= (length heard) 1))))))

(ert-deftest lumenna-settings-say-what-this-device-signs-in-with-and-import-with-a-token-asked-for ()
  (lumenna-test--with-store
    (lumenna-settings)
    (lumenna-test--goto "This device signs in with nothing.")
    (should (eq (get-text-property (point) 'face) 'lumenna-quiet))
    (forward-line 1)
    (should (equal (lumenna-test--line) "Import from Todoist"))
    (let (asked)
      ;; Hidden as it is typed, as a password is.
      (cl-letf (((symbol-function 'read-passwd) (lambda (prompt &rest _) (setq asked prompt) (signal 'quit nil))))
        (condition-case nil (lumenna-activate) (quit nil)))
      (should (string-match-p "API token" asked)))
    (lumenna-test--goto "Import from Todoist")
    (lumenna-test--goto "Add Calendar Account")
    (forward-line 1)
    (should (string-prefix-p "A sign-in is kept sealed on this device" (lumenna-test--line)))))

;;;; The day

(ert-deftest lumenna-the-day-opens-on-now-and-plans-a-sitting ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write the chapter")
    (lumenna-test--seed "block.add" :title "Focus" :at "00:00" :minutes 1440 :date "today")
    (lumenna-today)
    (should (string-match-p "Focus" (lumenna-test--line)))
    (lumenna-test--answering ("write the chapter, Inbox" "45m")
      (lumenna-act-assign))
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "planned for 45 minutes" (lumenna-test--line)))
    (lumenna-act-timer)
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "in progress, 45 minutes planned" (lumenna-test--line)))
    (lumenna-test--answering ("")
      (lumenna-act-planned-length))
    (lumenna-test--goto "write the chapter")
    (should-not (string-match-p "planned" (lumenna-test--line)))))

(ert-deftest lumenna-a-task-goes-in-a-work-block-the-core-offers-from-the-task ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write the chapter")
    (lumenna-test--seed "block.add" :title "Focus" :at "9am" :minutes 90 :date "tomorrow")
    (lumenna-test--seed "block.add" :title "Lunch" :at "noon" :minutes 30 :kind "break" :date "tomorrow")
    (lumenna-tasks)
    (lumenna-test--goto "write the chapter")
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _)
                   (setq offered (mapcar #'car choices))
                   (car offered)))
                ((symbol-function 'read-from-minibuffer) (lambda (&rest _) "30")))
        (lumenna-act-put-in-block))
      ;; Focus alone takes tasks; Another Day asks for a block further off.
      (should (equal (length offered) 2))
      (should (string-match-p ", 9:00 AM to 10:30 AM, Focus\\'" (car offered)))
      (should (equal (cadr offered) "Another Day")))
    (let ((plan (lumenna-call "plan" :date "tomorrow")))
      (should (equal (plist-get (aref (plist-get (aref (plist-get plan :blocks) 0) :assignments) 0) :planned_mins)
                     30)))))

(ert-deftest lumenna-a-sitting-pauses-resumes-and-stops ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write the chapter")
    (lumenna-test--seed "block.add" :title "Focus" :at "00:00" :minutes 1440 :date "today")
    (lumenna-today)
    (lumenna-test--answering ("write the chapter, Inbox" "")
      (lumenna-act-assign))
    (lumenna-test--goto "write the chapter")
    (lumenna-act-timer)
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "in progress" (lumenna-test--line)))
    (lumenna-act-timer)
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "paused" (lumenna-test--line)))
    ;; Paused, the sitting is still in progress: Stop is offered, Start is not.
    (should-not (seq-find (lambda (a) (equal (plist-get a :kind) "start_timer")) (lumenna-actions)))
    (lumenna-act-timer)
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "in progress" (lumenna-test--line)))
    (lumenna-act-stop-timer)
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "worked" (lumenna-test--line)))))

(ert-deftest lumenna-a-block-is-changed-a-field-at-a-time-and-a-break-can-take-tasks ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Train" :at "00:00" :minutes 1440 :date "today" :kind "break")
    (lumenna-today)
    (lumenna-test--goto "Train")
    (should-not (string-match-p "assigned" (lumenna-test--line)))
    (lumenna-test--answering ("Takes tasks" t)
      (lumenna-act-edit))
    (lumenna-test--goto "Train")
    (should (string-match-p "break block, now, takes tasks, nothing assigned" (lumenna-test--line)))
    (lumenna-test--answering ("Notes" "window seat")
      (lumenna-act-edit))
    (let ((id (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :id)))
      (should (equal (plist-get (lumenna-call "block.show" :id id) :notes) "window seat")))))

(ert-deftest lumenna-ret-on-a-series-is-the-cores-enter-its-form ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "tomorrow")
    (lumenna-blocks)
    (lumenna-test--goto "Deep work")
    (lumenna-test--answering ("Notes" "door shut")
      (lumenna-activate))
    (let ((id (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :id)))
      (should (equal (plist-get (lumenna-call "block.show" :id id) :notes) "door shut")))))

(ert-deftest lumenna-a-cancelled-day-is-listed-and-put-back ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Run" :at "7am" :minutes 30 :date "today" :repeat "every day")
    (lumenna-today)
    (lumenna-test--goto "Run")
    (lumenna-act-cancel-day)
    (lumenna-test--goto "Run")
    (should (string-match-p "cancelled for this day" (lumenna-test--line)))
    (lumenna-activate)
    (lumenna-test--goto "Run")
    (should-not (string-match-p "cancelled" (lumenna-test--line)))))

(ert-deftest lumenna-the-day-moves-between-days ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Dentist" :at "2pm" :minutes 60 :kind "event" :date "tomorrow")
    (lumenna-today)
    (should-not (lumenna--find "Dentist"))
    (lumenna-day-next)
    (goto-char (point-min))
    (should (search-forward "Dentist" nil t))
    (lumenna-day-previous)
    (goto-char (point-min))
    (should-not (search-forward "Dentist" nil t))))

;;;; The core's words

(ert-deftest lumenna-free-time-now-and-a-cancelled-day-are-said-in-the-cores-order ()
  (lumenna-test--with-store
    ;; From tomorrow: today, whose "now" is checked below, holds no block that now could fall
    ;; inside, whenever the test runs (at 07:08 UTC it fell inside today's Run, and the day said
    ;; the block under way instead).
    (lumenna-test--seed "block.add" :title "Run" :at "7am" :minutes 30 :date "tomorrow" :repeat "every day")
    (let ((display-time-24hr-format t))
      (lumenna-today)
      (should (seq-find (lambda (l) (string-match-p "\\`Now, [0-9][0-9]:[0-9][0-9]\\'" l)) (lumenna-test--lines)))
      (lumenna-day-next)
      (lumenna-test--goto "Run")
      (lumenna-act-cancel-day)
      (should (member "07:00, Run, cancelled for this day" (lumenna-test--lines)))
      (should (seq-find (lambda (l) (string-match-p "\\`Free, [0-9]+ hours?\\( [0-9]+ minutes?\\)?, [0-9:]+ to [0-9:]+\\'" l))
                        (lumenna-test--lines))))))

(ert-deftest lumenna-an-empty-list-says-the-cores-words-under-a-heading-without-its-count ()
  (lumenna-test--with-store
    (lumenna-blocks)
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "Blocks"))
    (forward-line 1)
    (should (equal (lumenna-test--line) "No blocks."))
    (should-error (lumenna-row) :type 'user-error)
    ;; The saved filters are a heading of the places, as every app's sidebar has them.
    (lumenna-filters)
    (should (equal (buffer-string) "Saved Filters\n"))
    (lumenna-devices)
    (should (equal (buffer-string) "Devices and Pairing\nNo devices are paired yet. Pair one to sync with it.\n"))
    (lumenna-test--seed "label.add" :name "calls")
    (lumenna-labels)
    (should (equal (lumenna-test--lines) '("Labels" "  calls, no open tasks")))))

(ert-deftest lumenna-going-to-a-day-and-a-new-filter-ask-the-cores-questions ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Dentist" :at "2pm" :minutes 60 :kind "event" :date "tomorrow")
    (lumenna-today)
    (let (asked (answers (list "tomorrow" "Urgent" "p1")))
      (cl-letf (((symbol-function 'read-from-minibuffer) (lambda (prompt &rest _) (push prompt asked) (pop answers)))
                ((symbol-function 'read-string) (lambda (prompt &rest _) (push prompt asked) (pop answers))))
        (call-interactively #'lumenna-day-go-to)
        (goto-char (point-min))
        (should (string-match-p "\\`Tomorrow\\. 1 block" (lumenna-test--line)))
        (should (search-forward "Dentist" nil t))
        (lumenna-filters)
        (lumenna-filter-add))
      (should (equal (reverse asked)
                     '("Go to day. A date, such as Friday, or 12 October. Day: "
                       "New saved filter. Name: "
                       "New saved filter. A filter, such as p1 & due before: friday. Query: "))))
    (should (equal (plist-get (aref (plist-get (lumenna-call "filter.list") :filters) 0) :name) "Urgent"))))

(ert-deftest lumenna-the-block-form-asks-in-the-cores-words-the-name-last ()
  (lumenna-test--with-store
    (let (asked examples (answers (list "Run" "today" "7am" "30" "Work" "")))
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (prompt _initial &optional _map _read _history example)
                   (push prompt asked) (push example examples) (pop answers)))
                ((symbol-function 'completing-read) (lambda (prompt &rest _) (push prompt asked) (pop answers))))
        (lumenna-add-block))
      ;; Each example is the field's, a M-n away; the kind is a choice.
      (should (equal (reverse examples) '("Deep work" "today" "9am" "60" "every weekday")))
      (should (equal (reverse asked)
                     `("Name: " "The day it happens, or the first day it repeats. Day: "
                       "A time, such as 9am or 14:30. Starts at: " "Lasts, in minutes: "
                       ,(format-message "Changing it sets the three choices after it to the kind's own. Kind (default Work): ")
                       "Such as every weekday. Empty for once. Repeats: "))))
    (should (equal (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :title) "Run"))))

(ert-deftest lumenna-a-new-block-starts-when-the-core-says-for-the-day-typed ()
  (lumenna-test--with-store
    (lumenna-test--seed "config.set" :key "day-start" :value "07:30")
    (let (initials (answers (list "Run" "tomorrow" nil "30" "Work" "")))
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (_prompt initial &rest _)
                   (push initial initials)
                   (let ((answer (pop answers))) (or answer initial))))
                ((symbol-function 'completing-read) (lambda (&rest _) (pop answers))))
        (lumenna-add-block))
      ;; Another day starts when the day does; the start field begins there.
      (should (equal (nth 2 (reverse initials)) "07:30")))
    (should (equal (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :due_time) "07:30"))))

(ert-deftest lumenna-a-destructive-question-says-what-it-does-then-asks-it ()
  (lumenna-test--with-store
    (lumenna-test--seed "label.add" :name "calls")
    (lumenna-labels)
    (lumenna-test--goto "calls")
    (let (asked)
      (cl-letf (((symbol-function 'yes-or-no-p) (lambda (prompt) (setq asked prompt) nil)))
        (lumenna-act-delete))
      (should (equal asked "Tasks wearing it stay; they just stop showing it. Delete calls? ")))))

(ert-deftest lumenna-menus-and-the-help-name-each-key-in-the-cores-words ()
  (lumenna-test--with-store
    (lumenna--connection)
    (should (equal (lumenna-word '(kinds "mark_done" "mark_not_done")) "Mark Done or Mark Not Done"))
    (should (equal (lumenna-word '(command "new-block")) "New Block"))
    (let* ((label (lambda (thing) (eval (plist-get thing :label) t)))
           (menu (lumenna--menu 'lumenna-day-mode))
           (day (seq-find (lambda (group) (and (consp group) (equal (funcall label (cdr group)) "The Day")))
                          (cddr (cdr menu)))))
      (should (equal (funcall label (cdr menu)) "Lumenna"))
      (should day)
      (should (seq-find (lambda (item) (and (vectorp item) (equal (funcall label (append (seq-drop item 2) nil)) "New Block")))
                        day)))))

;;;; Organising

(ert-deftest lumenna-a-project-is-made-renamed-archived-and-shows-its-tasks ()
  (lumenna-test--with-store
    (lumenna-projects)
    (lumenna-test--answering ("Wrok")
      (lumenna-project-add))
    (lumenna-test--goto "Wrok")
    (lumenna-test--answering ("Work")
      (lumenna-act-rename))
    (lumenna-test--goto "Work")
    (lumenna-act-archive)
    (lumenna-test--goto "Work")
    (should (string-match-p "archived" (lumenna-test--line)))
    ;; The answer is the whole line, so it includes the project the list began with.
    (lumenna-test--answering ("#Work ship it")
      (lumenna-project-add-task))
    (lumenna-test--goto "Work")
    (lumenna-activate)
    (should (equal (lumenna-test--titles "#Work") '("ship it")))
    (goto-char (point-min))
    (should (search-forward "ship it" nil t))))

(ert-deftest lumenna-two-projects-of-one-name-are-made-one-by-a-key ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Work")
    (lumenna-test--twin "Work")
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna-projects)
    (lumenna-test--goto "Work")
    (should (eq (key-binding "M") 'lumenna-act-merge))
    (let ((asked nil))
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _) (setq asked (mapcar #'car choices)) (car asked))))
        (lumenna-act-merge))
      (should (= (length asked) 1)))
    (should (= (length (lumenna-test--places "Work")) 1))
    ;; One whose name none shares has nothing to merge with, in the app's words.
    (lumenna-test--goto "Garden")
    (should-error (lumenna-act-merge) :type 'user-error)))

(ert-deftest lumenna-labels-merge-and-filters-are-saved-and-requeried ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "ring the bank @calls")
    (lumenna-test--seed "label.add" :name "cals")
    (lumenna-labels)
    (lumenna-test--goto "cals")
    (lumenna-test--answering ("calls")
      (lumenna-act-merge))
    (should (equal (mapcar (lambda (r) (plist-get r :title))
                           (append (plist-get (lumenna-call "label.list") :rows) nil))
                   '("calls")))
    (lumenna-filters)
    (lumenna-test--answering ("Urgent" "p1")
      (lumenna-filter-add))
    (lumenna-test--goto "Urgent")
    (lumenna-test--answering ("p1 | p2")
      (lumenna-act-change-query))
    (should (equal (plist-get (aref (plist-get (lumenna-call "filter.list") :filters) 0) :query) "p1 | p2"))))

;;;; Typing

(ert-deftest lumenna-completion-offers-projects-and-counts-in-bytes ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Work")
    (with-temp-buffer
      (insert "café #Wo")
      (let ((found (funcall (lumenna--completion "quick-add"))))
        (should found)
        (should (member "#Work" (nth 2 found)))
        (should (equal (buffer-substring (nth 0 found) (nth 1 found)) "#Wo"))))))

;;;; Keys and their help

(ert-deftest lumenna-every-key-a-help-lists-is-bound-to-its-command-there ()
  (let ((owners '(lumenna-command-map)))
    (mapatoms (lambda (symbol) (when (get symbol 'lumenna-keys) (push symbol owners))))
    (should (memq 'lumenna-devices-mode owners))
    (dolist (owner owners)
      ;; In a buffer in that mode: a derived mode's map takes its parent's keys
      ;; only once the mode has run.
      (with-temp-buffer
        (let ((map (if (fboundp owner) (progn (funcall owner) (current-local-map)) (symbol-value owner))))
          (dolist (group (lumenna--key-groups owner))
            (dolist (binding (cdr group))
              (should (equal (list owner (car binding) (keymap-lookup map (car binding)))
                             (list owner (car binding) (nth 2 binding)))))))))))

(ert-deftest lumenna-every-command-a-help-lists-is-in-the-menu-bar-too ()
  (let (modes)
    (mapatoms (lambda (symbol) (when (and (get symbol 'lumenna-keys) (fboundp symbol)) (push symbol modes))))
    (dolist (mode modes)
      (with-temp-buffer
        (funcall mode)
        (dolist (group (lumenna--key-groups mode))
          (dolist (binding (cdr group))
            (should (equal (list mode (nth 2 binding))
                           (list mode (and (seq-find (lambda (keys) (equal (aref keys 0) 'menu-bar))
                                                     (where-is-internal (nth 2 binding) (current-local-map)))
                                           (nth 2 binding)))))))))
    (dolist (group (get 'lumenna-command-map 'lumenna-keys))
      (dolist (binding (cdr group))
        (should (seq-find (lambda (keys) (equal (seq-take keys 3) [menu-bar tools lumenna]))
                          (where-is-internal (nth 2 binding) global-map)))))))

(ert-deftest lumenna-help-lists-a-lists-keys-once-and-runs-one-there ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "buy milk")
    (lumenna-tasks)
    (lumenna-test--goto "buy milk")
    (let ((list (current-buffer)))
      (lumenna-help)
      (should (derived-mode-p 'lumenna-help-mode))
      (goto-char (point-min))
      (should (string-match-p "\\`Keys in Lumenna: Tasks\\." (lumenna-test--line)))
      ;; The list's own RET, not the one every list has; and each key once.
      (should (= (how-many "^  RET: ") 1))
      (lumenna-test--goto "RET: Open It, or Fold a Heading")
      (lumenna-test--goto "Every List")
      (lumenna-test--goto "  u: Undo")
      (lumenna-test--goto "  c: Mark Done or Mark Not Done")
      (lumenna-activate)
      (should (eq (current-buffer) list))
      (should (equal (lumenna-test--titles) nil)))))

;;;; Emacs's own conventions

(ert-deftest lumenna-the-minibuffer-reads-a-line-back-before-it-is-entered ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "ring the bank p1")
    (let (said)
      (cl-letf (((symbol-function 'minibuffer-contents-no-properties) (lambda () "call mum tomorrow p2 @calls"))
                (lumenna-announce-function (lambda (text _) (setq said text))))
        (with-temp-buffer
          (setq lumenna--syntax "quick-add")
          (lumenna-read-back)
          (should (string-match-p "\\`call mum, due tomorrow.*priority 2.*new label calls" said))
          (cl-letf (((symbol-function 'minibuffer-contents-no-properties) (lambda () "p1")))
            (setq lumenna--syntax "filter")
            (lumenna-read-back)
            (should (string-match-p "1 task" said))))))))

(ert-deftest lumenna-a-field-of-ones-own-reads-back-as-typed-never-as-a-filter ()
  (lumenna-test--with-store
    (let (said)
      (cl-letf (((symbol-function 'minibuffer-contents-no-properties) (lambda () "Client=Acme"))
                (lumenna-announce-function (lambda (text _) (setq said text))))
        (with-temp-buffer
          (setq lumenna--syntax "field")
          (lumenna-read-back)
          (should (equal said "Client=Acme")))))))

(ert-deftest lumenna-a-list-takes-emacs-undo-as-the-stores-and-goes-to-items-by-imenu ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "buy milk")
    (lumenna-test--seed "task.add" :text "post the letter")
    (lumenna-tasks)
    (should (eq (key-binding (kbd "C-/")) 'lumenna-undo))
    (should (eq (command-remapping 'undo-redo) 'lumenna-redo))
    (let ((index (funcall imenu-create-index-function)))
      (goto-char (cdr (assoc "post the letter" index)))
      (should (equal (lumenna-test--line) "post the letter")))
    (call-interactively (key-binding (kbd "C-/")))
    (should (equal (lumenna-test--titles) '("buy milk")))))

(ert-deftest lumenna-a-lists-commands-are-marked-for-it-and-global-ones-are-not ()
  (should (memq 'lumenna-tasks-mode (function-get 'lumenna-act-done 'command-modes)))
  (should (memq 'lumenna-task-mode (function-get 'lumenna-act-done 'command-modes)))
  (should (memq 'lumenna-list-mode (function-get 'lumenna-refresh 'command-modes)))
  (dolist (global '(lumenna-undo lumenna-redo lumenna lumenna-search lumenna-add lumenna-today))
    (should-not (function-get global 'command-modes))))

;;;; Settings and connecting

(ert-deftest lumenna-a-time-setting-reads-and-takes-hours-and-minutes ()
  (lumenna-test--with-store
    (lumenna-settings)
    (lumenna-test--goto "Day starts")
    (should (string-match-p "Day starts, 08:00" (lumenna-test--line)))
    (lumenna-test--answering ("9:30am")
      (lumenna-activate))
    (lumenna-test--goto "Day starts, 09:30")))

(ert-deftest lumenna-a-setting-offers-the-options-the-core-gives-it ()
  (lumenna-test--with-store
    (lumenna-settings)
    (lumenna-test--goto "Automatic backups")
    (should (equal (lumenna-test--line) "Automatic backups, Every day"))
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _) (setq offered (mapcar #'car choices)) "Every week")))
        (lumenna-activate))
      (should (equal offered '("Every 12 hours" "Every day" "Every week" "Off"))))
    (lumenna-test--goto "Automatic backups, Every week")))

(defun lumenna-test--until (done)
  "Wait until DONE, a function of no arguments, is true: what `lum daemon'
answers comes when it comes."
  (let ((deadline (+ (float-time) 20)))
    (while (and (not (funcall done)) (< (float-time) deadline))
      (accept-process-output nil 0.05))
    (should (funcall done))))

(defun lumenna-test--has-line (text)
  "Whether this buffer has a line that is TEXT."
  (save-excursion
    (goto-char (point-min))
    (re-search-forward (concat "^" (regexp-quote text) "$") nil t)))

(defmacro lumenna-test--with-daemon (&rest body)
  "Run BODY against a fresh store, `lum daemon' stood in for by a script whose
service is the file `installed'; `said' collects what was announced.  The
script refuses to install while the file `refuse' exists, as `lum' would say."
  (declare (indent 0))
  `(lumenna-test--with-store
     (let* ((installed (expand-file-name "installed" profile))
            (refuse (expand-file-name "refuse" profile))
            (lumenna--daemon-program (expand-file-name "lum-daemon" profile))
            said
            (lumenna-announce-function (lambda (announcement _notices) (push announcement said))))
       (skip-unless (not (eq system-type 'windows-nt)))
       (with-temp-file lumenna--daemon-program
         (insert "#!/bin/sh\n"
                 "for verb; do :; done\n"
                 "case \"$verb\" in\n"
                 "  install) if [ -e '" refuse "' ]; then echo 'lum: launchctl refused' >&2; exit 1; fi\n"
                 "           touch '" installed "' ;;\n"
                 "  uninstall) rm -f '" installed "' ;;\n"
                 "esac\n"
                 "if [ -e '" installed "' ]; then on=true; else on=false; fi\n"
                 "printf '{\"version\": 1, \"result\": \"change\", \"announcement\": \"\", \"changed\": false, "
                 "\"service\": {\"installed\": %s, \"running\": false}}\\n' $on\n"))
       (set-file-modes lumenna--daemon-program #o755)
       ,@body)))

(ert-deftest lumenna-sync-in-the-background-is-a-setting-as-lum-finds-the-daemon ()
  (lumenna-test--with-store
    (lumenna-settings)
    ;; The real `lum', asked only whether it is installed: on a fresh profile it is not.
    (lumenna-test--until (lambda () (lumenna-test--has-line "Sync in the background, Off")))))

(ert-deftest lumenna-sync-in-the-background-installs-and-removes-the-daemon-and-says-the-cores-sentence ()
  (lumenna-test--with-daemon
    (lumenna-settings)
    (lumenna-test--until (lambda () (lumenna-test--has-line "Sync in the background, Off")))
    (lumenna-test--goto "Sync in the background")
    (lumenna-test--answering ("On")
      (lumenna-activate))
    (lumenna-test--until (lambda () (member "The sync daemon is on. It starts when you log in" said)))
    (should (file-exists-p installed))
    (should (lumenna-test--has-line "Sync in the background, On"))
    (lumenna-test--goto "Sync in the background")
    (lumenna-test--answering ("Off")
      (lumenna-activate))
    (lumenna-test--until (lambda () (member "The sync daemon is off" said)))
    (should-not (file-exists-p installed))
    (should (lumenna-test--has-line "Sync in the background, Off"))))

(ert-deftest lumenna-sync-in-the-background-refused-says-why-and-stays-off ()
  (lumenna-test--with-daemon
    (with-temp-file refuse)
    (lumenna-settings)
    (lumenna-test--until (lambda () (lumenna-test--has-line "Sync in the background, Off")))
    (lumenna-test--goto "Sync in the background")
    (lumenna-test--answering ("On")
      (lumenna-activate))
    (lumenna-test--until (lambda () (member "That could not be changed: launchctl refused" said)))
    (should-not (file-exists-p installed))
    (should (lumenna-test--has-line "Sync in the background, Off"))))

(ert-deftest lumenna-a-tasks-priority-is-chosen-by-the-cores-words ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "file taxes")
    (lumenna-tasks)
    (lumenna-test--goto "file taxes")
    (lumenna-activate)
    (lumenna-test--goto "Priority: Priority 4, none")
    (lumenna-test--answering ("Priority 1, highest")
      (lumenna-activate))
    (lumenna-test--goto "Priority: Priority 1, highest")))

(ert-deftest lumenna-the-places-are-the-cores-and-a-heading-adds-one ()
  (lumenna-test--with-store
    (lumenna)
    (lumenna-test--goto "Projects")
    (lumenna-test--answering ("Garden")
      (lumenna-test--act-named "New Project"))
    (lumenna-test--goto "  Garden")
    (lumenna-activate)
    (should (derived-mode-p 'lumenna-tasks-mode))
    ;; The app went to the project it made on screen 0; Home is back there all the same.
    (with-current-buffer "*Lumenna*"
      (should (plist-get lumenna--view :home)))))

(ert-deftest lumenna-home-lists-the-places-then-its-own-actions-and-opens-a-place-in-a-buffer-of-its-own ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna)
    (should (equal (buffer-name) "*Lumenna*"))
    ;; Home opens on its row in hand, the first place.
    (should (= (line-number-at-pos) 2))
    (should (equal (lumenna-test--line) "Today"))
    (goto-char (point-min))
    (should (equal (lumenna-test--line) "Home"))
    ;; The places, at their levels, then what can be done from anywhere, in the app's order.
    (should (equal (mapcar (lambda (text) (and (search-forward text nil t) (line-number-at-pos)))
                           '("Upcoming" "  Garden" "Review" "Time Report" "New Task" "Undo" "Redo" "What Should I Work On?" "Time Left" "Energy Today"
                             "Sync Now" "Settings" "Keyboard Shortcuts" "About Lumenna"))
                   (append '(3 9 14 16) (number-sequence 18 27))))
    (lumenna-test--goto "  Garden")
    (should (= (funcall outline-level) 3))
    ;; A heading folds, as the app folds it.
    (lumenna-test--goto "Projects")
    (lumenna-activate)
    (should-not (save-excursion (goto-char (point-min)) (search-forward "Garden" nil t)))
    (lumenna-test--goto "Projects")
    (lumenna-activate)
    ;; A place opens in its own buffer, and Home stays on screen 0, over every task.
    (lumenna-test--goto "  Garden")
    (lumenna-activate)
    (should (derived-mode-p 'lumenna-tasks-mode))
    (should (equal (buffer-name) "*Lumenna: Garden*"))
    (with-current-buffer "*Lumenna*"
      (should (plist-get lumenna--view :home))
      (should (equal (plist-get lumenna--view :quick_add) ""))
      ;; Its row in hand the place opened.
      (should (equal (plist-get (seq-find (lambda (entry) (equal (plist-get entry :key)
                                                                 (plist-get (plist-get lumenna--view :sidebar_held) :focus)))
                                          (append (plist-get lumenna--view :sidebar) nil))
                                :title)
                     "Garden")))
    (pop-to-buffer-same-window "*Lumenna*")
    ;; Its own actions are lines too: what the app runs, and what Emacs runs itself.
    (lumenna-test--goto "New Task")
    (lumenna-test--answering ("buy milk")
      (lumenna-activate))
    (should (equal (lumenna-test--titles) '("buy milk")))
    (lumenna-test--goto "Undo")
    ;; No row of the app's: a row's key refuses rather than run on the place last held.
    (should-error (lumenna-act-delete) :type 'user-error)
    (lumenna-activate)
    (should (equal (lumenna-test--titles) nil))
    (should (save-excursion (goto-char (point-min)) (search-forward "  Garden" nil t)))
    (lumenna-test--goto "Settings")
    (lumenna-activate)
    (should (derived-mode-p 'lumenna-settings-mode))))

(ert-deftest lumenna-a-screens-own-actions-are-the-apps-chosen-by-name-and-in-its-menu ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna-open-place (lumenna-test--place "Garden"))
    (should (equal (mapcar (lambda (item) (aref item 0)) (lumenna--screen-action-menu nil))
                   '("New Task..." "Filter Tasks" "New Project Inside..." "New Section..." "Undo" "Redo")))
    ;; One the app runs, by its key: what it asks is asked.
    (lumenna-test--answering ("New Project Inside" "Seeds")
      (lumenna-screen-action))
    (should (seq-find (lambda (entry) (and (equal (plist-get entry :title) "Seeds") (= (plist-get entry :depth) 2)))
                      (plist-get (buffer-local-value 'lumenna--view (lumenna--home-buffer)) :sidebar)))
    ;; The day's, from its own buffer.
    (lumenna-today)
    (should (equal (mapcar (lambda (a) (plist-get a :id)) (lumenna--screen-actions))
                   '("new-block" "previous-day" "next-day" "go-to-day" "go-to-now" "time-left" "print" "undo" "redo")))
    (let ((shown (plist-get (plist-get lumenna--view :day) :date)))
      (lumenna-screen-action "next-day")
      (should-not (equal (plist-get (plist-get lumenna--view :day) :date) shown)))))

(ert-deftest lumenna-devices-and-pairing-is-the-first-line-of-settings ()
  (lumenna-test--with-store
    (lumenna-settings)
    (goto-char (point-min))
    (lumenna-test--goto "Devices and Pairing")
    (should-not (save-excursion (goto-char (point-min)) (re-search-forward "^clock" nil t)))
    (lumenna-activate)
    (should (derived-mode-p 'lumenna-devices-mode))))

(ert-deftest lumenna-an-empty-code-is-refused-and-the-kill-ring-is-never-read ()
  (lumenna-test--with-store
    (let ((kill-ring nil) (kill-ring-yank-pointer nil) (interprogram-paste-function nil))
      (kill-new "theirs123")
      (lumenna-test--answering ("")
        (should (equal (cadr (should-error (lumenna--read-code) :type 'user-error))
                       "Type or paste the code the other device shows")))
      (lumenna-test--answering ("typed456")
        (should (equal (lumenna--read-code) "typed456"))))))

(ert-deftest lumenna-a-tasks-project-is-chosen-from-the-projects-with-their-level ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Work")
    (lumenna-test--seed "project.add" :name "Reports" :parent "Work")
    (lumenna-test--seed "task.add" :text "file the summary")
    (lumenna-tasks)
    (lumenna-test--goto "file the summary")
    (lumenna-activate)
    (lumenna-test--goto "Project:")
    (let (offered annotate required)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt collection _predicate require-match &rest _)
                   (setq offered (mapcar #'car collection)
                         required require-match
                         annotate (plist-get completion-extra-properties :annotation-function))
                   "Reports")))
        (lumenna-activate))
      (should (equal offered '("Inbox" "Work" "Reports")))
      (should (eq required t))
      (should (equal (funcall annotate "Reports") "  level 2"))
      (should (equal (funcall annotate "Work") "")))
    (lumenna-test--goto "Project: Reports")))

(defun lumenna-test--task-id (title)
  "The identifier of the task called TITLE, as the store lists it."
  (plist-get (seq-find (lambda (row) (equal (plist-get row :title) title))
                       (append (plist-get (lumenna-call "task.list") :rows) nil))
             :id))

(ert-deftest lumenna-a-tasks-section-is-a-field-only-where-its-project-has-sections-chosen-from-them ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Writing")
    (lumenna-test--seed "section.add" :project "Writing" :name "Drafts")
    (lumenna-test--seed "task.add" :text "outline the essay #Writing")
    (lumenna-test--seed "task.add" :text "file taxes")
    (lumenna-tasks)
    (lumenna-test--goto "file taxes")
    (lumenna-activate)
    ;; The Inbox has no sections: the form the app gives has no Section field.
    (goto-char (point-min))
    (should-not (search-forward "Section: " nil t))
    (lumenna-tasks)
    (lumenna-test--goto "outline the essay")
    (lumenna-activate)
    ;; Right after the project whose sections it offers.
    (lumenna-test--goto "Project: Writing")
    (forward-line 1)
    (should (string-prefix-p "Section: " (lumenna-test--line)))
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt collection &rest _) (setq offered (mapcar #'car collection)) "Drafts")))
        (lumenna-activate))
      (should (equal offered '("No Section" "Drafts"))))
    (lumenna-test--goto "Section: Drafts")
    (should (equal (plist-get (lumenna-call "task.show" :id (lumenna-test--task-id "outline the essay")) :section)
                   "Drafts"))))

;; No Section, the choice of none, is the core's words and comes first, so a section a person
;; gives that name reads the same.  Picked by its words alone, it took the task out of it.
(ert-deftest lumenna-return-on-a-section-folds-it-and-renames-an-empty-one ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Writing")
    (lumenna-test--seed "section.add" :project "Writing" :name "Drafts")
    (lumenna-test--seed "section.add" :project "Writing" :name "Ideas")
    (lumenna-test--seed "task.add" :text "outline the essay #Writing /Drafts")
    (lumenna-open-place (lumenna-test--place "Writing"))
    (let ((buffer (current-buffer)))
      (lumenna-test--goto "Drafts")
      (lumenna-activate)
      (should (eq (current-buffer) buffer))
      (should-not (string-match-p "outline the essay" (buffer-string)))
      (lumenna-test--goto "Drafts")
      (lumenna-activate)
      (should (string-match-p "outline the essay" (buffer-string)))
      (lumenna-test--goto "Ideas")
      (cl-letf (((symbol-function 'read-string) (lambda (&rest _) "Notes")))
        (lumenna-activate))
      (should (eq (current-buffer) buffer))
      (should (string-match-p "Notes" (buffer-string)))
      (should-not (string-match-p "Ideas" (buffer-string)))
      ;; A task's is still its details.
      (lumenna-test--goto "outline the essay")
      (lumenna-activate)
      (should (derived-mode-p 'lumenna-task-mode)))))

(ert-deftest lumenna-a-section-named-as-the-choice-of-none-is-still-chosen-and-kept ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Writing")
    (lumenna-test--seed "section.add" :project "Writing" :name "No Section")
    (lumenna-test--seed "task.add" :text "outline the essay #Writing")
    (cl-flet ((section () (plist-get (lumenna-call "task.show" :id (lumenna-test--task-id "outline the essay"))
                                     :section)))
      (lumenna-tasks)
      (lumenna-test--goto "outline the essay")
      (lumenna-activate)
      (lumenna-test--goto "Section: ")
      (let (offered)
        (cl-letf (((symbol-function 'completing-read)
                   (lambda (_prompt collection &rest _)
                     (setq offered (mapcar #'car collection))
                     (cadr offered))))
          (lumenna-activate))
        (should (equal offered '("No Section" "No Section (2)"))))
      (should (equal (section) "No Section"))
      ;; Return on the field as it stands keeps the section the task is in.
      (lumenna-test--goto "Section: No Section")
      (let (default)
        (cl-letf (((symbol-function 'completing-read)
                   (lambda (_prompt _collection _predicate _match _initial _history def &rest _)
                     (setq default def))))
          (lumenna-activate))
        (should (equal default "No Section (2)")))
      (should (equal (section) "No Section"))
      ;; And the choice of none still takes it out.
      (lumenna-test--goto "Section: No Section")
      (cl-letf (((symbol-function 'completing-read) (lambda (_prompt collection &rest _) (caar collection))))
        (lumenna-activate))
      (should-not (section)))))

(ert-deftest lumenna-move-to-section-is-the-shared-commands-and-a-section-is-a-heading ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Writing")
    (lumenna-test--seed "section.add" :project "Writing" :name "Drafts")
    (lumenna-test--seed "task.add" :text "outline the essay #Writing")
    (should (equal (lumenna-word '(command "move-to-section")) "Move to Section"))
    (lumenna-open-place (lumenna-test--place "Writing"))
    (lumenna-test--goto "outline the essay")
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _)
                   (setq offered (mapcar #'car choices))
                   (seq-find (lambda (line) (string-match-p "Drafts" line)) offered))))
        (lumenna-act-move-to-section))
      (should (seq-find (lambda (line) (string-match-p "Drafts" line)) offered)))
    (should (equal (plist-get (lumenna-call "task.show" :id (lumenna-test--task-id "outline the essay")) :section)
                   "Drafts"))
    ;; The section's row is read as a heading, because the app's item says it is one; the
    ;; task under it is not.
    (goto-char (point-min))
    (while (and (not (eobp)) (not (equal (plist-get (lumenna--row-here) :title) "Drafts")))
      (forward-line 1))
    (should-not (eobp))
    (should (eq (get-text-property (1- (line-end-position)) 'face) 'lumenna-heading))
    (lumenna-test--goto "outline the essay")
    (should-not (eq (get-text-property (1- (line-end-position)) 'face) 'lumenna-heading))))

(ert-deftest lumenna-a-task-in-an-archived-project-keeps-it-on-the-project-list ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Old")
    (lumenna-test--seed "task.add" :text "dusty #Old")
    (lumenna-test--seed "project.archive" :name "Old")
    (lumenna-tasks)
    (lumenna-test--goto "dusty")
    (lumenna-activate)
    (lumenna-test--goto "Project:")
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt collection &rest _) (setq offered (mapcar #'car collection)) "Old")))
        (lumenna-activate))
      (should (equal offered '("Inbox" "Old"))))))

(ert-deftest lumenna-the-pairing-code-is-copied-only-when-asked ()
  (lumenna-test--with-store
    (let ((kill-ring nil) (kill-ring-yank-pointer nil) (interprogram-cut-function nil)
          (lumenna--code-shown nil))
      (lumenna-devices)
      (let ((turn (list :screen lumenna--screen
                        :view (plist-put (copy-sequence lumenna--view) :devices
                                         (list :status "" :syncing :json-false
                                               :pairing (list :name "here" :theirs "" :mine "abc123"
                                                              :running t :waiting t))))))
        (setq lumenna--view (plist-get turn :view))
        (lumenna--pairing-turned turn))
      (should (null kill-ring))
      (lumenna-pair-copy-code)
      (should (equal (car kill-ring) "abc123")))))

(ert-deftest lumenna-a-running-daemon-is-used-over-its-socket ()
  (skip-unless (not (eq system-type 'windows-nt)))
  (lumenna-test--with-store
    (let ((daemon (start-process "lumenna-daemon" nil lumenna-lum-program
                                 "--profile" lumenna-profile "daemon" "run" "--local-only")))
      (unwind-protect
          (progn
            (with-timeout (20 (ert-fail "the daemon made no socket"))
              (while (not (lumenna--socket)) (sleep-for 0.1)))
            (lumenna-test--seed "task.add" :text "through the daemon")
            (should (eq (process-type (jsonrpc--process lumenna--connection)) 'network))
            (should (equal (lumenna-test--titles) '("through the daemon"))))
        (lumenna-disconnect)
        (delete-process daemon)))))

;;;; The planner

(defun lumenna-test--block-at (title kind at minutes date)
  (lumenna-test--seed "block.add" :title title :kind kind :at at :minutes minutes :date date))

(defmacro lumenna-test--planning (now &rest body)
  "Run BODY against a fresh store, proposals asked as at NOW, times in 24 hours.
`said' collects what was announced."
  (declare (indent 1))
  `(lumenna-test--with-store
     (let* ((lumenna-proposal--now (lambda () ,now))
            (display-time-24hr-format t)
            said
            (lumenna-announce-function (lambda (announcement notices) (push (cons announcement notices) said))))
       ,@body)))

(defun lumenna-test--lines ()
  "Every line of the buffer, without its properties."
  (split-string (buffer-substring-no-properties (point-min) (point-max)) "\n" t))

(ert-deftest lumenna-the-days-heading-offers-the-days-own-actions-and-what-to-work-on-says-why ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write the chapter p1 30m")
    (lumenna-test--seed "block.add" :title "Focus" :at "00:00" :minutes 1440 :date "today")
    (lumenna-today)
    (goto-char (point-min))
    (let ((kinds (mapcar (lambda (a) (plist-get a :kind)) (lumenna-actions))))
      (should (equal (seq-take kinds 5) '("plan_day" "replan" "check_in" "what_now" "end_day"))))
    (let (annotated)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _)
                   (let ((line (car (car choices))))
                     (setq annotated (funcall (plist-get completion-extra-properties :annotation-function) line))
                     (should-not (string-match-p "Suggested" line))
                     line))))
        (lumenna-day-what-now))
      (should (string-match-p "\\`  Suggested because priority 1" annotated)))
    (lumenna-test--goto "write the chapter")
    (should (string-match-p "in progress" (lumenna-test--line)))))

(ert-deftest lumenna-a-day-without-an-action-says-the-cores-sentence ()
  (lumenna-test--with-store
    (lumenna-today)
    (lumenna-day-previous)
    (should (equal (cadr (should-error (lumenna-day-replan) :type 'user-error))
                   "That does not apply here."))))

(ert-deftest lumenna-replan-says-its-proposal-and-shows-the-next-after-a-partial-apply ()
  (lumenna-test--planning "2030-01-15T10:40"
    (lumenna-test--block-at "Deep work" "work" "09:00" 120 "2030-01-15")
    (lumenna-test--block-at "Lunch" "break" "10:30" 30 "2030-01-15")
    (lumenna-test--block-at "Review" "work" "11:00" 60 "2030-01-15")
    (setq said nil)
    (lumenna-replan)
    (should (equal (caar said)
                   "Lunch moves from 10:30 to 11:00; Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes."))
    (should (equal (lumenna-test--lines)
                   '("Replan from Now. Lunch moves from 10:30 to 11:00; Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes."
                     "Lunch moves from 10:30 to 11:00, checked"
                     "Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes, checked"
                     "Make the Changes Checked. A change left unchecked is not made: what it would move stays where it is, and the rest of the day is proposed again around it"
                     "Other options"
                     "  Let Lunch shorten from 30 minutes to 15 minutes: 15 minutes less break. Then Review moves from 11:00 to 11:15 and shortens from 1 hour to 45 minutes."
                     "  Skip Lunch today, your only break left today. Then nothing else needs to change."
                     "  Skip Review today. Then Lunch moves from 10:30 to 11:00."
                     "Cancel")))
    (lumenna-test--goto "30 minutes, checked")
    (lumenna-proposal-toggle)
    (should (equal (caar said) "Make this change, not checked"))
    (should (string-suffix-p ", not checked" (lumenna-test--line)))
    (lumenna-test--goto "Make the Changes")
    (lumenna-activate)
    (should (equal (caar said) "Replanned: Lunch moves from 10:30 to 11:00. Lunch moves from 11:00 to 12:00."))
    ;; Lunch moved alone runs into Review, kept where it is: the core proposes again.
    (should (equal (buffer-name) "*Lumenna: Replan from Now*"))
    (should (member "Lunch moves from 11:00 to 12:00, checked" (lumenna-test--lines)))
    (lumenna-proposal-apply)
    (should-not (get-buffer "*Lumenna: Replan from Now*"))
    (let ((plan (lumenna-call "plan" :date "2030-01-15")))
      (should (equal (mapcar (lambda (b) (cons (plist-get b :title) (plist-get b :start)))
                             (append (plist-get plan :blocks) nil))
                     '(("Deep work" . "09:00") ("Review" . "11:00") ("Lunch" . "12:00")))))))

(ert-deftest lumenna-a-replan-with-nothing-to-change-says-so-with-no-button-and-a-stale-one-is-refused ()
  (lumenna-test--planning "2030-01-15T10:40"
    (lumenna-test--block-at "Deep work" "work" "09:00" 120 "2030-01-15")
    (lumenna-test--block-at "Lunch" "break" "10:30" 30 "2030-01-15")
    (lumenna-replan)
    ;; Meanwhile the day moves: the same proposal is made elsewhere.
    (let ((elsewhere (lumenna-call "replan" :clock "24-hour" :now "2030-01-15T10:40")))
      (lumenna-test--seed "replan.apply" :proposal elsewhere
                          :accepted (vconcat (plist-get elsewhere :changes)) :now "2030-01-15T10:40"))
    (setq said nil)
    (lumenna-proposal-apply)
    (let ((lines (lumenna-test--lines)))
      (should (string-match-p "the day has changed since this was proposed" (nth 1 lines)))
      (should (equal (nth 2 lines) "Nothing needs to change: the rest of the day still fits."))
      (should-not (seq-find (lambda (l) (string-prefix-p "Make the Changes" l)) lines))
      (should (equal (car (last lines)) "Cancel")))))

(ert-deftest lumenna-plan-the-day-gives-each-sitting-its-reason-and-plans-again-around-what-was-turned-down ()
  (lumenna-test--planning "2030-01-15T08:00"
    (lumenna-test--block-at "Deep work" "work" "09:00" 60 "2030-01-15")
    (lumenna-test--block-at "Admin" "work" "14:00" 60 "2030-01-15")
    (lumenna-test--seed "task.add" :text "write report p1 15m")
    (lumenna-test--seed "task.add" :text "email bob 30m")
    (lumenna-plan-the-day "2030-01-15")
    (should (equal (caar said) "Plans 2 tasks: write report and email bob in Deep work."))
    (should (member "write report goes in Deep work at 09:00, for 15 minutes, checked. Suggested because priority 1 and its estimate of 15 minutes fits the 1 hour left."
                    (lumenna-test--lines)))
    (lumenna-test--goto "email bob goes in")
    (lumenna-activate)
    (lumenna-proposal-apply)
    (should (equal (caar said) "Planned 1 task. Now: Plans 1 task: email bob in Admin."))
    (lumenna-test--goto "email bob goes in Admin at 14:00")
    (lumenna-proposal-apply)
    (should-not (get-buffer "*Lumenna: Plan the Day*"))
    (let ((blocks (append (plist-get (lumenna-call "plan" :date "2030-01-15") :blocks) nil)))
      (should (equal (mapcar (lambda (b) (mapcar (lambda (a) (plist-get a :title)) (plist-get b :assignments))) blocks)
                     '(("write report") ("email bob")))))))

(ert-deftest lumenna-plan-the-day-is-the-days-form-and-cancel-makes-nothing ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write report 15m")
    (lumenna-test--seed "block.add" :title "Deep" :at "9:00" :minutes 60 :date "tomorrow")
    (lumenna-today)
    (lumenna-day-next)
    (lumenna-day-plan)
    (should (equal (buffer-name) "*Lumenna: Plan the Day*"))
    (lumenna-proposal-cancel)
    (should-not (get-buffer "*Lumenna: Plan the Day*"))
    (should (equal (plist-get (aref (plist-get (lumenna-call "plan" :date "tomorrow") :blocks) 0) :assignments) []))))

(ert-deftest lumenna-a-tasks-history-is-the-last-line-of-its-own-screen-and-never-in-a-list ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "write the chapter")
    (lumenna-tasks)
    (should-not (seq-find (lambda (l) (string-match-p "made today" l)) (lumenna-test--lines)))
    (lumenna-test--goto "write the chapter")
    (lumenna-activate)
    (let ((lines (lumenna-test--lines)))
      (should (equal (car (last lines)) "History, made today"))
      ;; Its state is the core's line, its label then what it says.
      (should (seq-find (lambda (l) (string-prefix-p "State, unassigned" l)) lines)))))

(ert-deftest lumenna-a-tasks-buffer-has-its-start-and-deadline-after-due-and-changes-them ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "draft the essay") :task) :id)))
      (lumenna-tasks)
      (lumenna-test--goto "draft the essay")
      (lumenna-activate)
      (let ((lines (lumenna-test--lines)))
        (should (equal (seq-take (seq-drop-while (lambda (l) (not (string-prefix-p "Due:" l))) lines) 3)
                       '("Due: none" "Starts: none" "Deadline: none"))))
      (lumenna-test--goto "Deadline:")
      (lumenna-test--answering ("2030-03-08")
        (lumenna-activate))
      (lumenna-test--goto "Deadline: 2030-03-08")
      (lumenna-test--goto "Starts:")
      (lumenna-test--answering ("2030-03-01")
        (lumenna-activate))
      (lumenna-test--goto "Starts: 2030-03-01")
      (let ((task (lumenna-call "task.show" :id id)))
        (should (equal (list (plist-get task :start) (plist-get task :deadline)) '("2030-03-01" "2030-03-08")))))))

(ert-deftest lumenna-upcoming-lists-the-days-ahead-and-ret-shows-a-day-or-a-block-in-the-days-buffer ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "tomorrow")
    (let ((display-time-24hr-format t))
      (lumenna-upcoming)
      (should (derived-mode-p 'lumenna-upcoming-mode))
      (let ((upcoming (current-buffer))
            (day (lumenna--buffer-name (lumenna-word '(group "day")))))
        (should (string-prefix-p "Upcoming" (car (lumenna-test--lines))))
        (should (member "  09:00 to 10:00, Deep work, 1 hour, work block, nothing assigned" (lumenna-test--lines)))
        (lumenna-test--goto "Tomorrow")
        (lumenna-activate)
        ;; The day is shown in the day's buffer; Upcoming stays as it was.
        (should (equal (buffer-name (window-buffer)) day))
        (with-current-buffer day
          (should (string-prefix-p "Tomorrow" (car (lumenna-test--lines))))
          (should (seq-find (lambda (l) (string-match-p "Deep work" l)) (lumenna-test--lines))))
        (with-current-buffer upcoming
          (should (equal (plist-get lumenna--view :place) "Upcoming")))
        (switch-to-buffer upcoming)
        (lumenna-test--goto "Deep work")
        (lumenna-activate)
        (with-current-buffer day
          (should (string-prefix-p "Tomorrow" (car (lumenna-test--lines))))
          (should (string-match-p "Deep work" (lumenna-test--line))))))))

(ert-deftest lumenna-weeks-and-months-move-by-the-days-keys-and-ret-goes-down-to-a-day ()
  (lumenna-test--with-store
    (lumenna-weeks)
    (should (derived-mode-p 'lumenna-weeks-mode))
    (let ((weeks (current-buffer))
          (day (lumenna--buffer-name (lumenna-word '(group "day"))))
          (year (nth 5 (decode-time))))
      (lumenna-test--goto "Today")
      (lumenna-weeks-year)
      (should (string-match-p (format "%d, nothing planned" year) (car (lumenna-test--lines))))
      ;; Two on, whose first day is never near enough to be "tomorrow".
      (lumenna-day-next)
      (lumenna-day-next)
      (should (string-match-p (format "%d, nothing planned" (+ 2 year)) (car (lumenna-test--lines))))
      (should (string-prefix-p "January" (lumenna-test--line)))
      ;; A month is shown here, and a day in the day's buffer.
      (lumenna-activate)
      (should (eq (current-buffer) weeks))
      (should (string-match-p (format "January %d, nothing planned" (+ 2 year)) (car (lumenna-test--lines))))
      (should (string-match-p "1 January" (lumenna-test--line)))
      (lumenna-activate)
      (should (equal (buffer-name (window-buffer)) day))
      (with-current-buffer day
        (should (string-match-p "1 January" (car (lumenna-test--lines)))))
      (with-current-buffer weeks
        (should (equal (plist-get lumenna--view :place) "Weeks"))
        (should (string-match-p (format "January %d" (+ 2 year)) (car (lumenna-test--lines))))))))

(ert-deftest lumenna-a-month-shown-from-a-year-is-the-one-point-moved-to ()
  (lumenna-test--with-store
    (lumenna-weeks)
    (lumenna-weeks-year)
    (let ((year (nth 5 (decode-time))))
      (dolist (month '("January" "December"))
        (lumenna-test--goto month)
        (lumenna-weeks-month)
        (should (string-match-p (format "%s %d, nothing planned" month year) (car (lumenna-test--lines))))
        (lumenna-weeks-year)))))

;;;; The drawing

(defun lumenna-test--drawing ()
  "The drawing's buffer, once what was asked of the core has come."
  (let ((buffer (lumenna-drawing--buffer)))
    (lumenna-drawing--read)
    (let ((asked (buffer-local-value 'lumenna-drawing--asked buffer)) (tries 0))
      (while (and (< tries 100) (= 0 (buffer-size buffer)))
        (accept-process-output nil 0.05)
        (cl-incf tries))
      (should asked))
    ;; Whatever came first, the last asked for is drawn too.
    (accept-process-output nil 0.2)
    buffer))

(ert-deftest lumenna-v-draws-the-day-beside-its-list-and-puts-it-away-again ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Write the report" :at "9:00" :minutes 60)
    (lumenna-test--seed "block.add" :title "Call Kim" :at "9:30" :minutes 60)
    (lumenna-today)
    (let ((list (current-buffer)))
      (lumenna-test--goto "Write the report")
      (lumenna-drawing)
      ;; The person is still in the list.
      (should (eq (current-buffer) list))
      (with-current-buffer (lumenna-test--drawing)
        (goto-char (point-min))
        (should (search-forward "│Write the report" nil t))
        (forward-line 2)
        (should (string-match-p "│Call Kim" (buffer-substring (line-beginning-position) (line-end-position))))
        ;; The list's line at point is marked, and no other block.
        (let ((marked (mapconcat (lambda (o) (buffer-substring-no-properties (overlay-start o) (overlay-end o)))
                                 (overlays-in (point-min) (point-max)) " ")))
          (should (string-match-p "Write the report" marked))
          (should-not (string-match-p "Call Kim" marked)))
        ;; RET goes to the list's line for what is there.
        (goto-char (point-min))
        (search-forward "Call")
        (lumenna-drawing-visit))
      (should (string-match-p "Call Kim" (lumenna-test--line)))
      (lumenna-drawing)
      (should-not (lumenna-drawing--buffer)))))

(ert-deftest lumenna-a-week-is-drawn-with-its-days-titles-kept-over-it ()
  (lumenna-test--with-store
    (lumenna-weeks)
    (lumenna-weeks-week)
    (lumenna-drawing)
    (with-current-buffer (lumenna-test--drawing)
      (should (string-match-p "Mon [0-9]+ .*Sun [0-9]+" lumenna-drawing--titles))
      (should header-line-format)
      ;; The held day is marked by its title, whichever answer its key came in.
      (goto-char (point-min))
      (should (lumenna-drawing--titled (copy-sequence (lumenna-drawing--held)) lumenna-drawing--titles))
      ;; Drawn again, the cursor is in the day it was in.
      (let* ((window (get-buffer-window))
             (at (lambda ()
                   (save-excursion (goto-char (window-point window)) (list (line-number-at-pos) (current-column)))))
             (was (with-selected-window window (forward-line 3) (move-to-column 40) (funcall at))))
        (should (= 40 (cadr was)))
        (lumenna-test--drawing)
        (should (equal (funcall at) was))))
    (lumenna-drawing)))

(ert-deftest lumenna-a-block-dragged-in-the-drawing-is-moved ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Write the report" :at "9:00" :minutes 60)
    (lumenna-today)
    (let ((list (current-buffer)))
      (lumenna-drawing)
      (with-current-buffer (lumenna-test--drawing)
        (let ((window (get-buffer-window)) from to)
          (goto-char (point-min))
          (search-forward "Write")
          (setq from (list window (point) '(0 . 0) 0))
          (forward-line 2)
          (setq to (list window (point) '(0 . 0) 0))
          (lumenna-drawing-press (list 'down-mouse-1 from))
          ;; Drawn again before the button is let go of, it is still the block it went down on.
          (let ((inhibit-read-only t)) (remove-text-properties (point-min) (point-max) '(lumenna-block nil)))
          (lumenna-drawing-drag (list 'drag-mouse-1 from to))))
      (with-current-buffer list
        (lumenna-test--goto "Write the report")
        (should-not (string-match-p "9:00" (lumenna-test--line)))
        (should (string-match-p "10:00\\|9:30" (lumenna-test--line))))
      (lumenna-drawing))))

(ert-deftest lumenna-a-blocks-end-offers-to-carry-its-short-work-forward-from-the-notification ()
  (lumenna-test--reminding
    (lumenna-call "config.set" :key "default-block-reminders" :value "")
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--seed "block.add" :title "Admin" :at "9:00" :minutes 60 :date "2030-01-16")
    (lumenna-test--seed "task.add" :text "Essay")
    (let* ((plan (lumenna-call "plan" :date "2030-01-15"))
           (block (plist-get (aref (plist-get plan :blocks) 0) :id))
           (task (plist-get (aref (plist-get (lumenna-call "task.list") :rows) 0) :id)))
      (lumenna-call "assign" :task task :block block :date "2030-01-15" :minutes 90)
      (let ((sitting (plist-get (aref (plist-get (aref (plist-get (lumenna-call "plan" :date "2030-01-15") :blocks) 0)
                                                 :assignments)
                                      0)
                                :id)))
        (lumenna-call "stop" :assignment sitting :minutes 40)))
    (setq now "2030-01-15T09:58:00Z")
    (lumenna-test--deliver)
    (setq now "2030-01-15T10:00:30Z" said nil)
    (lumenna-test--deliver)
    (should (equal said '("Deep work is ending. Essay: 40 minutes of 1 hour 30 minutes. Carry the remaining 50 minutes to Admin tomorrow?")))
    (let ((notification (car shown)))
      (should (equal (plist-get notification :actions)
                     '("carry" "Carry Forward" "dismiss" "Dismiss" "snooze" "Snooze 10 Minutes" "default" "Deep work")))
      (funcall (plist-get notification :on-action) 1 "carry"))
    (should (equal (car said) "Carried forward Essay to Admin"))
    (should-not (lumenna-test--due))
    (let ((next (aref (plist-get (lumenna-call "plan" :date "2030-01-16") :blocks) 0)))
      (should (equal (plist-get (aref (plist-get next :assignments) 0) :planned_mins) 50)))))

(ert-deftest lumenna-the-due-list-carries-forward-only-where-a-reminder-offers-to ()
  (lumenna-test--reminding
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--deliver)
    (setq now "2030-01-15T08:55:30Z")
    (lumenna-test--deliver)
    (lumenna-reminders-due)
    (lumenna-test--goto "Deep work starts")
    ;; The app's list: a reminder without the button refuses its key in the core's words.
    (should (equal (cadr (should-error (lumenna-reminders-carry) :type 'user-error))
                   "That does not apply here."))
    (should (equal (cadr (should-error (lumenna-reminders-replan) :type 'user-error))
                   "That does not apply here."))
    (should (equal (length (lumenna-test--due)) 1))))

(ert-deftest lumenna-replan-offers-other-options-each-proposed-in-place-when-taken ()
  (lumenna-test--planning "2030-01-15T10:40"
    (lumenna-test--block-at "Deep work" "work" "09:00" 120 "2030-01-15")
    (lumenna-test--block-at "Lunch" "break" "10:30" 30 "2030-01-15")
    (lumenna-test--block-at "Review" "work" "11:00" 60 "2030-01-15")
    (lumenna-replan)
    (let ((lines (lumenna-test--lines)))
      (should (equal (seq-drop (member "Other options" lines) 1)
                     '("  Let Lunch shorten from 30 minutes to 15 minutes: 15 minutes less break. Then Review moves from 11:00 to 11:15 and shortens from 1 hour to 45 minutes."
                       "  Skip Lunch today, your only break left today. Then nothing else needs to change."
                       "  Skip Review today. Then Lunch moves from 10:30 to 11:00."
                       "Cancel"))))
    (lumenna-test--goto "Skip Lunch today")
    (lumenna-activate)
    (should (equal (caar said) "Lunch is skipped today."))
    (let ((lines (lumenna-test--lines)))
      (should (equal (nth 1 lines) "Lunch is skipped today, checked"))
      (should-not (member "Other options" lines)))))

(ert-deftest lumenna-a-blocks-work-outrunning-it-offers-replan-from-the-notification ()
  (lumenna-test--reminding
    (lumenna-call "config.set" :key "default-block-reminders" :value "")
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "2030-01-15")
    (lumenna-test--seed "block.add" :title "Meeting" :at "10:00" :minutes 60 :date "2030-01-15")
    (let ((block (plist-get (aref (plist-get (lumenna-call "plan" :date "2030-01-15") :blocks) 0) :id)))
      (dolist (task '(("Essay" . 40) ("Email" . 30)))
        (let ((id (plist-get (plist-get (lumenna-call "task.add" :text (car task)) :task) :id)))
          (lumenna-call "assign" :task id :block block :date "2030-01-15" :minutes (cdr task)))))
    (setq now "2030-01-15T08:58:00Z")
    (lumenna-test--deliver)
    (setq now "2030-01-15T09:00:30Z" said nil)
    (lumenna-test--deliver)
    (should (equal said '("Deep work has 1 hour left and 1 hour 10 minutes of work planned, more than it holds")))
    (let ((notification (car shown))
          (lumenna-proposal--now (lambda () "2030-01-15T09:01")))
      (should (equal (plist-get notification :actions)
                     '("replan" "Replan" "dismiss" "Dismiss" "snooze" "Snooze 10 Minutes" "default" "Deep work")))
      (funcall (plist-get notification :on-action) 1 "replan")
      (should (equal (buffer-name) "*Lumenna: Replan from Now*"))
      (lumenna-reminders-due)
      (lumenna-test--goto "Deep work has")
      (lumenna-reminders-replan)
      (should (equal (buffer-name) "*Lumenna: Replan from Now*")))))

(defun lumenna-test--sitting-today (title minutes)
  "A sitting of TITLE, a task made for it, planned for MINUTES in a block all of today.
Its id."
  (lumenna-test--seed "block.add" :title "Deep work" :at "00:00" :minutes 1439 :date "today")
  (let ((block (plist-get (aref (plist-get (lumenna-call "plan" :date "today") :blocks) 0) :id))
        (task (plist-get (plist-get (lumenna-call "task.add" :text title) :task) :id)))
    (lumenna-call "assign" :task task :block block :date "today" :minutes minutes)
    (plist-get (aref (plist-get (aref (plist-get (lumenna-call "plan" :date "today") :blocks) 0) :assignments) 0) :id)))

(ert-deftest lumenna-a-sittings-time-running-out-is-said-once-with-stop-timer-and-no-snooze ()
  (lumenna-test--reminding
    (lumenna-call "config.set" :key "default-block-reminders" :value "")
    (let ((sitting (lumenna-test--sitting-today "Essay" 25)))
      (lumenna-call "start" :assignment sitting))
    (setq now (lumenna-reminders--moment nil))
    (lumenna-test--deliver)
    (setq now (lumenna-reminders--moment (time-add nil (+ (* 25 60) 30))) said nil)
    (lumenna-test--deliver)
    (should (equal said '("Essay's 25 minutes are up")))
    (let ((notification (car shown)))
      (should (equal (plist-get notification :actions) '("stop" "Stop Timer" "dismiss" "Dismiss" "default" "Essay")))
      (funcall (plist-get notification :on-action) 1 "stop"))
    (should-not (lumenna-test--due))
    (let ((sitting (aref (plist-get (aref (plist-get (lumenna-call "plan" :date "today") :blocks) 0) :assignments) 0)))
      (should-not (lumenna--true (plist-get sitting :running))))))

(ert-deftest lumenna-the-due-list-stops-a-timer-whose-time-ran-out-and-refuses-snooze ()
  (lumenna-test--reminding
    (lumenna-call "config.set" :key "default-block-reminders" :value "")
    (let ((sitting (lumenna-test--sitting-today "Essay" 25)))
      (lumenna-call "start" :assignment sitting))
    (setq now (lumenna-reminders--moment nil))
    (lumenna-test--deliver)
    (setq now (lumenna-reminders--moment (time-add nil (+ (* 25 60) 30))))
    (lumenna-test--deliver)
    (lumenna-reminders-due)
    (lumenna-test--goto "Essay's 25 minutes")
    ;; Said once, never again: the app refuses Snooze, in its words.
    (should-error (lumenna-reminders-snooze) :type 'user-error)
    (should (equal (length (lumenna-test--due)) 1))
    (lumenna-reminders-stop)
    (should-not (lumenna-test--due))
    (let ((sitting (aref (plist-get (aref (plist-get (lumenna-call "plan" :date "today") :blocks) 0) :assignments) 0)))
      (should-not (lumenna--true (plist-get sitting :running))))))

(ert-deftest lumenna-time-left-says-the-timer-from-anywhere ()
  (lumenna-test--with-store
    (let* ((said nil)
           (lumenna-announce-function (lambda (announcement _notices) (push announcement said))))
      (lumenna-test--seed "start" :assignment (lumenna-test--sitting-today "Essay" 25))
      (lumenna-tasks)
      (lumenna-time-left)
      (should (string-prefix-p "The timer is running on Essay" (car said)))
      (should (string-match-p "25 minutes left of 25 minutes" (car said)))
      ;; Today's own key for it, among the day's.
      (lumenna-today)
      (setq said nil)
      (call-interactively (keymap-lookup lumenna-day-mode-map "T"))
      (should (string-prefix-p "The timer is running on Essay" (car said))))))

(ert-deftest lumenna-the-time-report-is-a-place-of-its-own-headings-over-totals ()
  (lumenna-test--with-store
    (lumenna-test--seed "stop" :assignment (lumenna-test--sitting-today "Essay" 25) :minutes 40)
    (lumenna-report)
    (should (equal (buffer-name) "*Lumenna: Time Report*"))
    (should (derived-mode-p 'lumenna-report-mode))
    (let ((lines (lumenna-test--lines)))
      (should (seq-find (lambda (l) (string-prefix-p "By Week" l)) lines))
      (should (seq-find (lambda (l) (string-match-p "This week, 40 minutes logged" l)) lines)))
    ;; A heading folds its totals, as the app folds it.
    (lumenna-test--goto "By Week")
    (lumenna-toggle)
    (should-not (seq-find (lambda (l) (string-match-p "This week" l)) (lumenna-test--lines)))
    ;; From anywhere, as the other places are.
    (lumenna-tasks)
    (call-interactively (keymap-lookup lumenna-command-map "g"))
    (should (equal (buffer-name) "*Lumenna: Time Report*"))))

(ert-deftest lumenna-a-colour-is-a-blank-mark-in-its-colour ()
  "A colour is spaces in its colour, blank to speech, and nothing without colour."
  (let ((teal '(:name "teal" :light "#00796B" :dark "#4DB6AC")))
    (cl-letf (((symbol-function 'display-color-p) (lambda (&rest _) t))
              ((symbol-function 'frame-parameter)
               (lambda (_frame parameter) (and (eq parameter 'background-mode) 'dark))))
      (let ((mark (lumenna--swatch teal)))
        (should (equal (substring-no-properties mark) "   "))
        (should (equal (plist-get (get-text-property 0 'face mark) :background) "#4DB6AC"))))
    (cl-letf (((symbol-function 'display-color-p) (lambda (&rest _) nil)))
      (should (equal (lumenna--swatch teal) "")))
    (should (equal (lumenna--swatch nil) ""))))

;;;; Connections, keys and exports

(ert-deftest lumenna-every-buffer-draws-its-screen-again-over-a-new-connection ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "before")
    (lumenna)
    (lumenna-tasks)
    (let ((tasks (current-buffer)))
      ;; The server goes, as a daemon does when the background setting reinstalls it.
      (jsonrpc-shutdown lumenna--connection)
      (lumenna-test--seed "task.add" :text "after")
      (with-current-buffer tasks
        (goto-char (point-min))
        (should (search-forward "before" nil t))
        (should (search-forward "after" nil t)))
      (with-current-buffer "*Lumenna*"
        (goto-char (point-min))
        (should (equal (lumenna-test--line) "Home"))
        (should (search-forward "Inbox" nil t))))))

(ert-deftest lumenna-disconnecting-stops-the-reminders-until-lumenna-connects-again ()
  (lumenna-test--with-store
    (let ((lumenna-reminders-mode nil)
          (lumenna-reminders--timer nil)
          (lumenna-reminders--asking nil)
          (lumenna-reminders--resume nil))
      (unwind-protect
          (progn
            (lumenna-call "task.list")
            (lumenna-reminders-mode 1)
            (should lumenna-reminders--timer)
            (lumenna-disconnect)
            (should-not lumenna-reminders-mode)
            (should-not lumenna-reminders--timer)
            (should-not (advice-function-member-p #'lumenna-reminders--focus-changed after-focus-change-function))
            (should-not lumenna--connection)
            (lumenna-call "task.list")
            (should lumenna-reminders-mode))
        (lumenna-reminders-mode -1)))))

(ert-deftest lumenna-a-new-saved-filters-query-is-read-in-the-filter-language ()
  (lumenna-test--with-store
    (let (read)
      (cl-letf (((symbol-function 'lumenna-read-line)
                 (lambda (prompt syntax &rest _) (push (cons prompt syntax) read) "p1"))
                ((symbol-function 'read-from-minibuffer) (lambda (&rest _) "Urgent"))
                ((symbol-function 'read-string) (lambda (&rest _) "Urgent")))
        (lumenna-filters)
        (lumenna-filter-add))
      (should (equal read '(("New saved filter. A filter, such as p1 & due before: friday. Query: " . "filter")))))
    (should (equal (plist-get (aref (plist-get (lumenna-call "filter.list") :filters) 0) :query) "p1"))))

(ert-deftest lumenna-d-on-a-trashed-tasks-details-deletes-it-from-the-trash ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "gone soon") :task) :id)))
      (lumenna-test--seed "task.rm" :id id)
      (lumenna-task-show id)
      (lumenna-test--answering (t)
        (lumenna-task-delete))
      (should (equal (lumenna-test--titles "deleted") nil)))))

(ert-deftest lumenna-what-the-calendars-heading-offers-is-done-from-any-line-of-its-list ()
  (lumenna-test--with-store
    (lumenna-calendars)
    (goto-char (point-max))
    (let (offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt table &rest _) (setq offered (all-completions "" table)) (signal 'quit nil))))
        (condition-case nil (lumenna-act-sign-in) (quit nil)))
      (should (member "iCloud" offered)))
    ;; With none in a set there is nothing to show only, which the app says.
    (should-error (lumenna-act-show-only) :type 'user-error)))

(ert-deftest lumenna-a-project-and-a-saved-filter-take-a-colour-by-its-key-as-a-label-does ()
  (dolist (map (list lumenna-projects-mode-map lumenna-labels-mode-map lumenna-filters-mode-map))
    (should (eq (keymap-lookup map "C") #'lumenna-act-colour))))

(ert-deftest lumenna-a-project-takes-an-emoji-by-its-key-and-no-line-shows-it ()
  (should (eq (keymap-lookup lumenna-projects-mode-map "E") #'lumenna-act-emoji))
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna-projects)
    (lumenna-test--goto "Garden")
    (lumenna-test--answering ("🌱")
      (lumenna-act-emoji))
    (should (equal (plist-get (seq-find (lambda (p) (equal (plist-get p :title) "Garden"))
                                        (append (plist-get (lumenna-call "project.list") :rows) nil))
                              :emoji)
                   "🌱"))
    (goto-char (point-min))
    (should-not (search-forward "🌱" nil t))))

(ert-deftest lumenna-a-tasks-emoji-is-changed-from-its-buffer-and-no-line-there-shows-it ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "plant beans") :task) :id)))
      (lumenna-task-show id)
      (goto-char (point-min))
      (lumenna-test--answering ("Emoji" "🫘")
        (lumenna-task-edit))
      (should (equal (plist-get (lumenna-call "task.show" :id id) :emoji) "🫘"))
      (should-not (seq-find (lambda (line) (string-prefix-p "Emoji" line)) (lumenna-test--lines)))
      (goto-char (point-min))
      (should-not (search-forward "🫘" nil t)))))

(ert-deftest lumenna-a-task-is-given-a-field-of-ones-own-in-its-buffer-which-shows-it ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "send the bill") :task) :id)))
      (lumenna-task-show id)
      (goto-char (point-min))
      (lumenna-test--answering ("Another field" "Client=Acme")
        (lumenna-task-edit))
      (should (member "Client: Acme" (lumenna-test--lines)))
      (goto-char (point-min))
      (lumenna-test--answering ("Client" "Acme Corp")
        (lumenna-task-edit))
      (should (member "Client: Acme Corp" (lumenna-test--lines))))))

;; A field of one's own can be called what one of Lumenna's is.
(ert-deftest lumenna-a-tasks-field-named-as-one-of-lumennas-is-a-line-and-a-choice-of-its-own ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "send the bill \"Title\"=Invoice") :task) :id)))
      (lumenna-task-show id)
      (lumenna-test--goto "Title: Invoice")
      (lumenna-refresh)
      (should (equal (lumenna-test--line) "Title: Invoice"))
      (goto-char (point-min))
      (lumenna-test--answering ("Title (2)" "Receipt")
        (lumenna-task-edit))
      (should (member "Title: send the bill" (lumenna-test--lines)))
      (should (member "Title: Receipt" (lumenna-test--lines))))))

(ert-deftest lumenna-a-blocks-field-named-as-one-of-lumennas-can-be-chosen-to-change ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Deep work" :at "9:00" :minutes 60 :date "tomorrow" :fields ["Place=Desk"])
    (lumenna-blocks)
    (lumenna-test--goto "Deep work")
    (lumenna-test--answering ("Place (2)" "Sofa")
      (lumenna-activate))
    (let ((block (aref (plist-get (lumenna-call "block.list") :rows) 0)))
      (should (equal (plist-get (aref (plist-get block :fields) 0) :text) "Sofa")))))

(ert-deftest lumenna-a-projects-field-is-picked-then-asked-what-it-says ()
  (should (eq (keymap-lookup lumenna-projects-mode-map "F") #'lumenna-act-fields))
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna-projects)
    (lumenna-test--goto "Garden")
    (lumenna-test--answering ("New Field" "Budget=500")
      (lumenna-act-fields))
    (should (equal (plist-get (aref (plist-get (seq-find (lambda (p) (equal (plist-get p :title) "Garden"))
                                                         (append (plist-get (lumenna-call "project.list") :rows) nil))
                                               :fields)
                                    0)
                              :text)
                   "500"))))

(ert-deftest lumenna-an-export-is-one-the-app-offers-saved-where-the-person-says ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "exported")
    (lumenna-settings)
    (let ((file (expand-file-name "out.md" lumenna-profile))
          offered)
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt choices &rest _)
                   (setq offered (mapcar #'cdr choices))
                   (car (rassoc "markdown" choices))))
                ((symbol-function 'read-file-name) (lambda (&rest _) file)))
        (lumenna-export)
        ;; Where to keep it is asked once the turn that made it has been taken.
        (let ((deadline (+ (float-time) 10)))
          (while (and (not (file-exists-p file)) (< (float-time) deadline))
            (accept-process-output nil 0.05))))
      (should (equal offered '("json" "markdown" "org" "ics" "todotxt")))
      (with-temp-buffer
        (insert-file-contents file)
        (should (search-forward "exported" nil t))))))

(ert-deftest lumenna-a-csv-of-an-unknown-column-is-asked-about-as-it-is-imported ()
  (lumenna-test--with-store
    (lumenna-settings)
    (let ((file (expand-file-name "Work.csv" lumenna-profile)))
      (with-temp-file file (insert "Task,Client\nCall the bank,Acme\n"))
      (lumenna-test--answering ("A field of its own, called Client")
        (lumenna-import file))
      (should (equal (plist-get (aref (plist-get (lumenna-call "task.list" :query "Client=Acme") :rows) 0) :title)
                     "Call the bank")))))

(ert-deftest lumenna-a-task-put-off-five-times-is-asked-about-in-the-review-and-answered-there ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "call the dentist tomorrow")
    (let ((id (plist-get (aref (plist-get (lumenna-call "task.list") :rows) 0) :id)))
      (dolist (days '(2 3 4 5 6))
        (lumenna-test--seed "task.edit" :id id :due (format "in %d days" days)))
      (lumenna-review)
      (should (derived-mode-p 'lumenna-review-mode))
      (lumenna-test--goto "call the dentist")
      (should (string-match-p "put off 5 times" (thing-at-point 'line t)))
      (let (offered)
        (cl-letf (((symbol-function 'completing-read)
                   (lambda (_prompt choices &rest _) (setq offered (mapcar #'car choices)) "Take Its Date Away")))
          (lumenna-act-reconsider))
        (should (equal offered '("Keep It" "Take Its Date Away" "Drop It"))))
      (should-not (plist-get (lumenna-call "task.show" :id id) :due))
      (should-not (seq-find (lambda (l) (string-match-p "call the dentist" l)) (lumenna-test--lines))))))

;;;; What is typed is never lost, nor written over what came in meanwhile

(defun lumenna-test--id ()
  "The identifier of the store's one task."
  (plist-get (aref (plist-get (lumenna-call "task.list") :rows) 0) :id))

(defun lumenna-test--notes ()
  "The notes of the store's one task, as the store has them."
  (plist-get (lumenna-call "task.show" :id (lumenna-test--id)) :notes))

(ert-deftest lumenna-notes-are-saved-though-their-tasks-buffer-is-gone ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (lumenna-task-show (lumenna-test--id))
    (let ((origin (current-buffer)))
      (lumenna-task-edit "notes")
      (should (derived-mode-p 'lumenna-notes-mode))
      (insert "not the cactus")
      (kill-buffer origin))
    (let ((notes (current-buffer)))
      (lumenna-notes-save)
      (should-not (buffer-live-p notes)))
    (should (equal (lumenna-test--notes) "not the cactus"))))

(ert-deftest lumenna-notes-whose-task-was-deleted-for-good-meanwhile-stay-in-their-buffer ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (let ((id (lumenna-test--id)))
      (lumenna-task-show id)
      (lumenna-task-edit "notes")
      (insert "not the cactus")
      (let ((notes (current-buffer)))
        (lumenna-test--seed "task.rm" :id id)
        (lumenna-test--seed "task.erase" :id id :confirm t)
        (with-current-buffer notes
          (should-error (lumenna-notes-save) :type 'user-error)
          (should (equal (buffer-string) "not the cactus")))
        (should (buffer-live-p notes))))))

(ert-deftest lumenna-notes-that-could-not-be-saved-are-still-there-to-save-again ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (lumenna-task-show (lumenna-test--id))
    (lumenna-task-edit "notes")
    (insert "not the cactus")
    (let ((notes (current-buffer)) (program lumenna-lum-program))
      (jsonrpc-shutdown lumenna--connection)
      (let ((lumenna-lum-program "no-such-lum")) (should-error (lumenna-notes-save)))
      (should (equal lumenna-lum-program program))
      (should (buffer-live-p notes))
      (with-current-buffer notes
        (should (equal (buffer-string) "not the cactus"))
        (lumenna-notes-save))
      (should-not (buffer-live-p notes)))
    (should (equal (lumenna-test--notes) "not the cactus"))))

(ert-deftest lumenna-notes-being-typed-are-gone-back-to-never-written-over ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (let ((id (lumenna-test--id)))
      (lumenna-task-show id)
      (lumenna-task-edit "notes")
      (insert "half typed")
      (lumenna-task-show id)
      (lumenna-task-edit "notes")
      (should (equal (buffer-string) "half typed"))
      ;; Another task of the same title has notes of its own.
      (lumenna-test--seed "task.add" :text "water plants")
      (let ((other (seq-find (lambda (row) (not (equal (plist-get row :id) id)))
                             (plist-get (lumenna-call "task.list") :rows))))
        (lumenna-task-show (plist-get other :id))
        (lumenna-task-edit "notes")
        (should (equal (buffer-string) "")))
      (set-buffer-modified-p nil))))

(ert-deftest lumenna-a-field-or-notes-left-as-they-were-write-nothing-over-an-edit-from-elsewhere ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (let ((id (lumenna-test--id)))
      (lumenna-test--seed "task.edit" :id id :notes "old")
      (lumenna-task-show id)
      ;; The prompt is open while another device's edit comes in; RET with nothing typed.
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (_prompt initial &rest _)
                   (lumenna-test--seed "task.edit" :id id :title "water the ferns")
                   initial)))
        (lumenna-task-edit "title"))
      (should (equal (lumenna-test--titles) '("water the ferns")))
      (lumenna-task-edit "notes")
      (lumenna-test--seed "task.edit" :id id :notes "new")
      (lumenna-notes-save)
      (should (equal (lumenna-test--notes) "new")))))

(ert-deftest lumenna-a-field-refused-is-asked-again-with-why-and-left-as-it-was-on-quitting ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "water plants")
    (lumenna-task-show (lumenna-test--id))
    (let ((answers '("not a day" "tomorrow")) asked)
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (prompt initial &rest _) (push (cons prompt initial) asked) (pop answers))))
        (lumenna-task-edit "due"))
      (should (= (length asked) 2))
      (should (string-match-p "not a day" (car (car asked))))
      (should (equal (cdr (car asked)) "not a day")))
    (should (plist-get (lumenna-call "task.show" :id (lumenna-test--id)) :due))
    ;; Refused, then let go: nothing of it is left to be saved with the next field.
    (let ((answers '("not a day")))
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (&rest _) (or (pop answers) (signal 'quit nil)))))
        (should (eq 'quit (condition-case nil (lumenna-task-edit "due") (quit 'quit))))))
    (should-not (lumenna--true (plist-get (plist-get lumenna--view :details) :dirty)))
    (lumenna-test--answering ("water the ferns")
      (lumenna-task-edit "title"))
    (should (equal (lumenna-test--titles) '("water the ferns")))))

(ert-deftest lumenna-going-to-now-puts-point-on-it-though-it-was-in-hand-already ()
  (lumenna-test--with-store
    (lumenna-today)
    (lumenna-day-today)
    (let ((now (lumenna-test--line)))
      (goto-char (point-min))
      (should-not (equal (lumenna-test--line) now))
      (lumenna-day-today)
      (should (equal (lumenna-test--line) now)))))

(ert-deftest lumenna-the-same-wrong-answer-twice-is-refused-and-asked-again ()
  (lumenna-test--with-store
    (lumenna-today)
    (let ((answers '("blursday" "blursday" "2030-01-15")) (count 0))
      (cl-letf (((symbol-function 'read-from-minibuffer) (lambda (&rest _) (cl-incf count) (pop answers))))
        (lumenna-day-go-to))
      (should (= count 3)))
    (should (equal (plist-get (plist-get lumenna--view :day) :date) "2030-01-15"))))

(ert-deftest lumenna-reading-a-filter-back-leaves-the-list-as-it-was ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "ring the bank p1")
    (lumenna-test--seed "task.add" :text "buy milk")
    (lumenna-tasks)
    (let (said (lumenna--reading-for (current-buffer)))
      (cl-letf (((symbol-function 'minibuffer-contents-no-properties) (lambda () "p1"))
                (lumenna-announce-function (lambda (text _) (setq said text))))
        (with-temp-buffer
          (setq lumenna--syntax "filter")
          (lumenna-read-back)))
      (should (string-match-p "1 task" said)))
    (lumenna-refresh)
    (lumenna-test--goto "ring the bank")
    (lumenna-test--goto "buy milk")))

;;;; What asks by itself waits for the minibuffer

(ert-deftest lumenna-a-question-that-comes-by-itself-waits-for-the-minibuffer-to-be-free ()
  (let ((depth 1) asked)
    (cl-letf (((symbol-function 'minibuffer-depth) (lambda () depth)))
      (lumenna--when-minibuffer-free (lambda (what) (push what asked)) "the words")
      (should-not asked)
      ;; Another question opened as the first closed: it waits again.
      (run-hooks 'minibuffer-exit-hook)
      (sleep-for 0.05)
      (should-not asked)
      (setq depth 0)
      (run-hooks 'minibuffer-exit-hook)
      (sleep-for 0.05)
      (should (equal asked '("the words")))
      (run-hooks 'minibuffer-exit-hook)
      (sleep-for 0.05)
      (should (equal asked '("the words"))))))

;; Nothing here looks for a device or waits for one: `lum rpc' looks under the
;; one service name every Lumenna does, so a test that looked could meet another
;; test, or a person pairing.  What the app would say of a pairing is given instead.

(defmacro lumenna-test--with-pairing (&rest body)
  "Run BODY in the Devices buffer with a pairing open, SENT what is sent of it.
\(told PLIST) has the app say PLIST of the pairing."
  (declare (indent 0))
  `(lumenna-test--with-store
     (lumenna-devices)
     (lumenna--pair (list :Open "here"))
     (let ((sent nil) (lumenna--words-asked nil) (lumenna--code-shown nil)
           (send (symbol-function 'lumenna-send)))
       (cl-letf (((symbol-function 'lumenna-send)
                  (lambda (event &optional screen)
                    (let ((of (plist-get (plist-get event :Devices) :Pair)))
                      (if of (push of sent) (funcall send event screen)))))
                 ((symbol-function 'told)
                  (lambda (pairing)
                    (let* ((view (copy-sequence lumenna--view))
                           (devices (copy-sequence (plist-get view :devices))))
                      (setq devices (plist-put devices :pairing pairing))
                      (lumenna--turned (list :screen lumenna--screen :lines lumenna--lines
                                             :view (plist-put view :devices devices)))))))
         ,@body))))

(defun lumenna-test--asked (number &rest words)
  "A pairing asking question NUMBER about WORDS."
  (list :running t :waiting :json-false :number number :words (vconcat words)
        :matching (format "Compare them: %s." (string-join words ", "))))

(ert-deftest lumenna-pairing-looks-on-this-network-waits-with-a-code-or-takes-one ()
  (lumenna-test--with-pairing
    (call-interactively #'lumenna-pair)
    (should (equal sent '("Find")))
    (setq sent nil)
    (call-interactively #'lumenna-pair-wait)
    (should (equal sent '("Wait")))
    (setq sent nil)
    (lumenna-pair "bcdf-ghjk")
    (should (equal sent '("Join" (:Code "bcdf-ghjk"))))))

(ert-deftest lumenna-an-answer-about-the-words-names-its-question-and-each-is-asked-once ()
  (lumenna-test--with-pairing
    (let ((asked 0) (answers '(nil t)))
      (cl-letf (((symbol-function 'yes-or-no-p) (lambda (_) (setq asked (1+ asked)) (pop answers))))
        (told (lumenna-test--asked 4 "aardvark" "bison" "cobra"))
        (told (lumenna-test--asked 4 "aardvark" "bison" "cobra"))
        (sleep-for 0.05)
        (should (equal sent '((:Answer (:number 4 :matched :json-false)))))
        ;; The same words again are another question.
        (told (lumenna-test--asked 5 "aardvark" "bison" "cobra"))
        (sleep-for 0.05)
        (should (= asked 2))
        (should (equal (car sent) '(:Answer (:number 5 :matched t))))))))

(ert-deftest lumenna-a-question-taken-back-closes-and-answers-nothing ()
  (lumenna-test--with-pairing
    (let ((outcome 'unasked) (buffer (current-buffer)))
      (cl-letf (((symbol-function 'yes-or-no-p)
                 (lambda (_)
                   (setq outcome 'open)
                   (with-current-buffer buffer
                     (told (list :running t :waiting t :mine "bcdf-ghjk" :number 1)))
                   (sleep-for 0.2)
                   (setq outcome 'answered)
                   t)))
        (told (lumenna-test--asked 1 "aardvark" "bison" "cobra"))
        (sleep-for 0.3)
        (should (eq outcome 'open))
        (should-not sent)
        ;; One taken back before it could be asked is not asked at all.
        (setq outcome 'unasked)
        (told (lumenna-test--asked 2 "aardvark" "bison" "cobra"))
        (told (list :running t :waiting t :mine "bcdf-ghjk" :number 2))
        (sleep-for 0.05)
        (should (eq outcome 'unasked))
        (should-not sent)))))

(ert-deftest lumenna-quitting-the-words-question-gives-up-the-pairing ()
  (lumenna-test--with-pairing
    (cl-letf (((symbol-function 'yes-or-no-p) (lambda (_) (signal 'quit nil))))
      (told (lumenna-test--asked 1 "aardvark" "bison" "cobra"))
      (sleep-for 0.05)
      (should (equal sent '("Cancel"))))))

(ert-deftest lumenna-killing-the-devices-buffer-closes-its-screen-and-the-pairing-with-it ()
  (lumenna-test--with-pairing
    (let ((screen lumenna--screen) (notify (symbol-function 'jsonrpc-notify)) closed)
      (cl-letf (((symbol-function 'jsonrpc-notify)
                 (lambda (connection method params)
                   (when (eq method 'app.close) (push (plist-get params :screen) closed))
                   (funcall notify connection method params))))
        (kill-buffer))
      (should (equal closed (list screen))))))

;;;; A connection made again

(ert-deftest lumenna-a-new-connection-keeps-point-the-filter-and-the-day ()
  (lumenna-test--with-store
    (dolist (text '("ring the bank p1" "buy stamps p1" "sort the post p1" "buy milk"))
      (lumenna-test--seed "task.add" :text text))
    (lumenna-tasks)
    (lumenna-tasks-filter "p1")
    (lumenna-test--goto "sort the post")
    (let ((tasks (current-buffer)) day)
      (lumenna-today)
      (setq day (current-buffer))
      (lumenna-day-next)
      (let ((shown (plist-get (plist-get lumenna--view :day) :date)) said)
        (jsonrpc-shutdown lumenna--connection)
        (let ((lumenna-announce-function (lambda (text _) (push text said))))
          (lumenna--connection))
        (should-not said)
        (with-current-buffer day
          (should (equal (plist-get (plist-get lumenna--view :day) :date) shown))))
      (with-current-buffer tasks
        (should (string-match-p "sort the post" (lumenna-test--line)))
        (should-not (save-excursion (goto-char (point-min)) (search-forward "buy milk" nil t)))))))

;;;; Places in buffers of their own

(ert-deftest lumenna-two-projects-of-one-name-each-have-a-buffer-of-their-own ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Work")
    (lumenna-test--twin "Work")
    (let* ((places (lumenna-test--places "Work"))
           (buffers (mapcar (lambda (place) (save-window-excursion (lumenna-open-place place) (current-buffer))) places)))
      (should (= (length places) 2))
      (should-not (eq (car buffers) (cadr buffers)))
      (should (equal (mapcar #'buffer-name buffers) '("*Lumenna: Work*" "*Lumenna: Work*<2>")))
      ;; A task added in each goes to that one, and is listed there alone.
      (cl-loop for buffer in buffers for title in '("ship it" "bill it") do
               (with-current-buffer buffer
                 (lumenna-test--answering ((concat (plist-get lumenna--view :quick_add) title))
                   (lumenna-add))))
      (cl-loop for buffer in buffers for (here there) in '(("ship it" "bill it") ("bill it" "ship it")) do
               (with-current-buffer buffer
                 (lumenna-test--goto here)
                 (should-not (save-excursion (goto-char (point-min)) (search-forward there nil t)))))
      ;; Opened again, each is shown in its own.
      (should (equal (mapcar (lambda (place) (save-window-excursion (lumenna-open-place place) (current-buffer))) places) buffers))
      ;; Renamed, it is still its own, under its new name.
      (lumenna-test--seed "project.rename" :name (plist-get (plist-get (cadr places) :Project) :id) :to "Office")
      (should (eq (save-window-excursion (lumenna-open-place (lumenna-test--place "Office")) (current-buffer)) (cadr buffers)))
      (should (equal (buffer-name (cadr buffers)) "*Lumenna: Office*")))))

(ert-deftest lumenna-ret-on-a-project-in-the-review-opens-its-own-buffer ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Orchard")
    ;; A project made two years ago, by its identifier, and never reviewed: due for it.
    (let* ((exported (plist-get (lumenna-call "export" :format "json") :content))
           (id (and (string-match "\"id\": *\"\\([^\"]+\\)\",[^{}]*\"name\": *\"Orchard\"" exported) (match-string 1 exported)))
           (file (expand-file-name "old.json" profile)))
      (with-temp-file file
        (insert (string-replace "Orchard" "Garden" (string-replace id "0190a000-0000-7000-8000-000000000001" exported))))
      (lumenna-test--seed "import" :file file))
    (lumenna-test--seed "task.add" :text "sow beans #Garden")
    (lumenna-review)
    (let ((review (current-buffer)))
      (lumenna-test--goto "Garden")
      (lumenna-activate)
      (should (equal (buffer-name) "*Lumenna: Garden*"))
      (should (derived-mode-p 'lumenna-tasks-mode))
      (lumenna-test--goto "sow beans")
      (with-current-buffer review
        (should (equal (plist-get lumenna--view :place) "Review"))
        (lumenna-test--goto "Garden")))))

(ert-deftest lumenna-looking-ahead-has-the-weeks-and-opens-a-project-in-its-own-buffer ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna-test--seed "task.add" :text "sow beans 30m #Garden")
    (lumenna-ahead)
    (should (derived-mode-p 'lumenna-ahead-mode))
    (lumenna-test--goto "Workload")
    (let ((ahead (current-buffer)))
      (lumenna-test--goto "Garden")
      (lumenna-activate)
      (should (equal (buffer-name) "*Lumenna: Garden*"))
      (with-current-buffer ahead
        (should (equal (plist-get lumenna--view :place) "Ahead"))))))

(ert-deftest lumenna-the-projects-are-listed-though-home-folds-them ()
  (lumenna-test--with-store
    (lumenna-test--seed "project.add" :name "Garden")
    (lumenna)
    (lumenna-test--goto "Projects")
    (lumenna-toggle)
    (should-not (save-excursion (goto-char (point-min)) (search-forward "Garden" nil t)))
    (lumenna-projects)
    (lumenna-test--goto "Garden")))

(ert-deftest lumenna-about-says-every-line-the-core-gives ()
  (lumenna-test--with-store
    (lumenna)
    (let (said)
      (let ((lumenna-announce-function (lambda (first rest) (setq said (cons first rest)))))
        (lumenna-about))
      (should (equal said (append (lumenna-words :about_lines) nil)))
      (should (seq-find (lambda (line) (string-match-p "issues" line)) said)))))

(ert-deftest lumenna-a-new-block-asks-every-field-with-a-prefix ()
  (lumenna-test--with-store
    (lumenna-today)
    (let ((current-prefix-arg '(4)) asked)
      (cl-letf (((symbol-function 'read-from-minibuffer)
                 (lambda (prompt initial &rest _) (push prompt asked)
                   (cond ((string-prefix-p "Name:" prompt) "Garden") ((string-prefix-p "Notes:" prompt) "bring gloves") (t initial))))
                ((symbol-function 'completing-read)
                 (lambda (prompt choices &rest _) (push prompt asked) (car (car choices))))
                ((symbol-function 'y-or-n-p) (lambda (prompt &rest _) (push prompt asked) t)))
        (call-interactively #'lumenna-day-add-block))
      (should (> (length asked) (length lumenna--new-block-fields)))
      ;; All day by then, it is asked how many days it lasts, and no start.
      (should (seq-some (lambda (prompt) (string-search "Lasts, in days" prompt)) asked))
      (should-not (seq-some (lambda (prompt) (string-search "Starts at" prompt)) asked)))
    (let* ((id (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :id))
           (block (lumenna-call "block.show" :id id)))
      (should (equal (plist-get block :notes) "bring gloves"))
      (should (equal (plist-get block :days) 1)))))

(ert-deftest lumenna-a-blocks-meeting-opens-in-the-browser-or-says-it-cannot ()
  (lumenna-test--with-store
    (lumenna-test--seed "block.add" :title "Standup" :at "00:00" :minutes 1440 :date "today" :link "meet.example.com/abc")
    (lumenna-today)
    (lumenna-test--goto "Standup")
    (let* (opened said (lumenna-announce-function (lambda (text _) (push text said))))
      (cl-letf (((symbol-function 'browse-url) (lambda (address &rest _) (push address opened))))
        (lumenna-act-kind '("join"))
        (with-timeout (5 (ert-fail "nothing opened")) (while (not opened) (accept-process-output nil 0.05))))
      (should (equal opened '("https://meet.example.com/abc")))
      (cl-letf (((symbol-function 'browse-url) (lambda (&rest _) (error "No browser"))))
        (lumenna-act-kind '("join"))
        (with-timeout (5 (ert-fail "nothing said")) (while (not said) (accept-process-output nil 0.05))))
      (should (equal said '("Nothing on this device can open https://meet.example.com/abc."))))))

(ert-deftest lumenna-a-command-a-sitting-lacks-goes-to-its-task ()
  (lumenna-test--with-store
    (let ((task (plist-get (plist-get (lumenna-test--seed "task.add" :text "write the chapter") :task) :id)))
      (lumenna-test--seed "block.add" :title "Focus" :at "00:00" :minutes 1440 :date "today")
      (lumenna-test--seed "assign" :task task :block (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :id) :date "today")
      (lumenna-today)
      (lumenna-test--goto "write the chapter")
      (should (eq (key-binding "c") 'lumenna-act-done))
      (should (eq (key-binding "b") 'lumenna-act-put-in-block))
      ;; Its reminders are its task's, listed as a task's own are.
      (save-window-excursion
        (lumenna-act-reminders)
        (should (derived-mode-p 'lumenna-reminder-list-mode)))
      (let (said)
        (let ((lumenna-announce-function (lambda (text _) (push text said)))) (lumenna-act-done))
        (should (equal said '("Completed write the chapter"))))
      (should (equal (lumenna-test--titles) nil))
      ;; A block holds no one task: refused, in the app's words.
      (lumenna-test--goto "Focus")
      (should-error (lumenna-act-done) :type 'user-error))))

(ert-deftest lumenna-a-block-longer-than-a-day-is-refused-in-the-cores-words-and-asked-again ()
  (lumenna-test--with-store
    (let (shown asked)
      (cl-letf (((symbol-function 'message) (lambda (&rest args) (when (car args) (push (apply #'format args) shown)))))
        (lumenna-test--answering ("Sabbath" "today" "00:00" "1500" "Work" "" "Lasts, in minutes" "1440")
          (let ((read (symbol-function 'completing-read)))
            (cl-letf (((symbol-function 'completing-read) (lambda (prompt &rest rest) (push prompt asked) (apply read prompt rest))))
              (lumenna-add-block)))))
      (should (member "a block can last at most 24 hours" shown))
      (should (string-prefix-p "a block can last at most 24 hours. " (car asked))))
    (should (equal (plist-get (aref (plist-get (lumenna-call "block.list") :rows) 0) :title) "Sabbath"))))

;;;; Rows of one record

(ert-deftest lumenna-a-task-on-two-days-of-upcoming-is-two-rows-each-its-own ()
  (lumenna-test--with-store
    (let ((id (plist-get (plist-get (lumenna-test--seed "task.add" :text "Essay in 3 days") :task) :id)))
      (lumenna-test--seed "task.edit" :id id :start "tomorrow")
      (lumenna-open-place "Upcoming")
      (goto-char (point-min))
      (search-forward "Essay")
      (search-forward "Essay")
      (beginning-of-line)
      (let ((second (line-number-at-pos)))
        ;; Read past by a redraw nobody asked for, point stays on the later row.
        (lumenna-test--seed "task.add" :text "buy milk")
        (should (= (line-number-at-pos) second))
        ;; A change made from it lands on it.
        (lumenna-test--answering ("High") (lumenna-test--act-named "Energy"))
        (should (string-match-p "Essay" (lumenna-test--line)))
        (should (= (line-number-at-pos) second))
        ;; Done from it, the task leaves both days.
        (lumenna-press "toggle")
        (should-not (save-excursion (goto-char (point-min)) (search-forward "Essay" nil t)))))))

;;;; Point, and an app slow to answer

(ert-deftest lumenna-a-redraw-leaves-point-where-it-was-in-its-line-or-on-a-heading ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "Buy milk")
    (lumenna-test--seed "task.add" :text "Essay on whales")
    (lumenna-tasks)
    (lumenna-test--goto "Essay")
    (search-forward "on wh")
    (lumenna-test--seed "task.add" :text "Aardvark p1")
    (should (looking-at-p "ales"))
    (lumenna-refresh)
    (should (looking-at-p "ales"))
    ;; On the heading, whose words change with the list, it stays on the heading.
    (goto-char (point-min))
    (forward-char 2)
    (lumenna-test--seed "task.add" :text "Zebra")
    (should (= (line-number-at-pos) 1))
    (lumenna-refresh)
    (should (= (line-number-at-pos) 1))))

(ert-deftest lumenna-a-redraw-leaves-point-on-its-own-line-of-the-notes ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "Essay")
    (let ((id (plist-get (car (append (plist-get (lumenna-call "task.list") :rows) nil)) :id)))
      (lumenna-test--seed "task.edit" :id id :notes "One\nTwo and more\nThree")
      (lumenna-task-show id)
      (goto-char (point-min))
      (search-forward "Two and")
      (lumenna-test--seed "task.add" :text "Another")
      (lumenna-refresh)
      (should (looking-at-p " more")))))

(ert-deftest lumenna-a-redraw-leaves-point-where-it-is-in-each-window ()
  (lumenna-test--with-store
    (dolist (title '("Buy milk" "Essay" "Water the plants")) (lumenna-test--seed "task.add" :text title))
    (save-window-excursion
      (delete-other-windows)
      (lumenna-tasks)
      (let ((other (split-window)) (buffer (current-buffer)))
        (lumenna-test--goto "Buy milk")
        (set-window-point other (save-excursion (lumenna-test--goto "Water") (point)))
        (lumenna-test--seed "task.add" :text "Aardvark p1")
        (should (string-match-p "Buy milk" (lumenna-test--line)))
        (with-selected-window other
          (should (eq (current-buffer) buffer))
          (should (string-match-p "Water" (lumenna-test--line))))))))

(ert-deftest lumenna-an-app-slow-to-answer-is-said-and-its-question-asked-when-it-comes ()
  (lumenna-test--with-store
    (lumenna-test--seed "task.add" :text "Essay")
    (lumenna-tasks)
    (lumenna-test--goto "Essay")
    (let ((slow t) (lumenna--patience 0.1) (asked 0) (request (symbol-function 'jsonrpc-request)))
      (cl-letf (((symbol-function 'jsonrpc-request)
                 (lambda (connection method &rest more)
                   (if (and slow (eq method 'app.still)) :json-false (apply request connection method more))))
                ((symbol-function 'completing-read) (lambda (&rest _) (cl-incf asked) "High")))
        (should (string-match-p "still working"
                                (cadr (should-error (lumenna-test--act-named "Energy") :type 'user-error))))
        ;; What it asked is not lost, nor asked while it is still at work.
        (sleep-for 0.5)
        (should (= asked 0))
        (setq slow nil lumenna--patience 30)
        (with-timeout (10) (while (= asked 0) (accept-process-output nil 0.05)))
        (lumenna--settle)
        (should (= asked 1))
        (should-not (plist-get lumenna--view :asking))
        ;; Answered, it is the task's.
        (lumenna-task-show (plist-get (lumenna-row) :id))
        (should (string-match-p "Energy: High" (buffer-string)))))))

(ert-deftest lumenna-fields-of-one-name-are-told-apart-from-one-already-numbered ()
  (should (equal (lumenna--unique '(("Title" . 1) ("Title" . 2) ("Title (2)" . 3) ("Title" . 4) ("Due" . 5)))
                 '(("Title" . 1) ("Title (3)" . 2) ("Title (2)" . 3) ("Title (4)" . 4) ("Due" . 5)))))

(ert-deftest lumenna-each-sound-is-played-once-by-the-one-table-both-speech-systems-read ()
  (require 'lumenna-voice)
  (let (played)
    (cl-letf (((symbol-function 'emacspeak-auditory-icon) (lambda (icon) (push icon played))))
      (dolist (event lumenna-voice-events)
        (setq played nil)
        (lumenna-voice--sound (car event) nil)
        (should (equal played (list (plist-get (cdr event) :cue))))
        ;; What Emacsvox says it is, beside the same cue.
        (should (and (plist-get (cdr event) :role) (plist-get (cdr event) :event)))))))

(provide 'lumenna-test)

;;; lumenna-test.el ends here
