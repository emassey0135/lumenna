;;; lumenna-tasks.el --- Lumenna's task lists and task details -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0

;;; Commentary:

;; Task lists (every task, a project's, a label's, a saved filter's, a search,
;; the trash), each a screen of the app's, and one task's details, a screen of
;; its own, where each field is changed in the minibuffer.  Every change goes
;; through the app and is undoable with u.

;;; Code:

(require 'lumenna)

;;;; Lists

(defun lumenna--list-rows ()
  "The heading and rows of the list this buffer's screen shows.
The heading is the place's name, then how the list reads back: the query
understood, its count, what it could not find."
  (let* ((list (plist-get lumenna--view :list))
         (items (append (plist-get list :items) nil))
         (lines (append (plist-get lumenna--lines :list) nil))
         (offered (plist-get list :offered))
         (rows (delq nil (cl-mapcar (lambda (item line)
                                      (unless (lumenna--true (plist-get item :hidden))
                                        ;; A list's rows name their actions in short, each
                                        ;; held once in the list: put in place of the row's.
                                        (append (list :key (plist-get item :key)
                                                      :text (plist-get line :text)
                                                      :actions (mapcar (lambda (at) (aref offered at))
                                                                       (plist-get item :actions)))
                                                ;; A row heading those beneath it (a section, a
                                                ;; day of Upcoming, a heading of the report) is
                                                ;; read in the headings' face and voice: the
                                                ;; core's say, never a test of its role here.
                                                (and (lumenna--true (plist-get item :heading))
                                                     (list :face 'lumenna-heading))
                                                (plist-get item :row))))
                                    items lines))))
    (setq-local lumenna--empty (plist-get list :empty))
    (cons (lumenna--heading (plist-get lumenna--view :title)
                            ;; An empty list says so in the line under its heading.
                            (and rows (plist-get lumenna--lines :readback))
                            (and (null rows) (plist-get list :refusal)))
          rows)))

(define-derived-mode lumenna-tasks-mode lumenna-list-mode "Lumenna Tasks"
  "A list of tasks, subtasks folded under their task.
RET shows a task, and folds a project's section; ? shows every command.

\\{lumenna-tasks-mode-map}"
  (lumenna--mode-name '(command "go-tasks"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  (setq-local lumenna--activate #'lumenna--tasks-activate))

(defun lumenna--tasks-activate (row)
  "RET on ROW, the core's Enter: a task's details, which are a buffer here.
Any other row, a project's section, presses it (`open'): the section folds, or
is renamed with nothing under it."
  (if (equal (plist-get row :role) "task")
      (lumenna-task-show (plist-get row :id))
    (lumenna-press "open")))

(defun lumenna--place-title (place)
  "What PLACE, as the app names it, is called in its buffer's name: the command
that goes there names it, and the day's buffer is its group's."
  (pcase place
    ("Tasks" (lumenna-word '(command "go-tasks"))) ("Trash" (lumenna-word '(command "go-trash")))
    ("Blocks" (lumenna-word '(command "go-blocks"))) ("History" (lumenna-word '(command "go-history")))
    ("Upcoming" (lumenna-word '(command "go-upcoming")))
    ("Weeks" (lumenna-word '(command "go-weeks")))
    ("Ahead" (lumenna-word '(command "go-ahead")))
    ("Review" (lumenna-word '(command "go-review")))
    ("Report" (lumenna-word '(command "go-report")))
    ("Today" (lumenna-word '(group "day")))
    ;; A project, a label or a saved filter: (:Project (:id ID :name NAME)).
    ((pred consp) (plist-get (cadr place) :name))
    (_ (format "%s" place))))

(defvar-local lumenna--place nil
  "The place this buffer was opened on, as the app names it.")

(defun lumenna--same-place-p (a b)
  "Whether A and B, as the app names places, are one place.
A project, a label or a saved filter is known by its identifier: two can share
a name, and one renamed is still itself."
  (if (and (consp a) (consp b))
      (and (eq (car a) (car b)) (equal (plist-get (cadr a) :id) (plist-get (cadr b) :id)))
    (equal a b)))

(defun lumenna--place-buffer-name (place)
  "The name of PLACE's buffer, its own though another place has its name.
The buffer showing a project, label or saved filter already is renamed as the
place now is; a second of one name is told from the first as Emacs tells
buffers, by a number."
  (let* ((name (lumenna--buffer-name (lumenna--place-title place)))
         (showing (and (consp place)
                       (seq-find (lambda (buffer)
                                   (and (buffer-local-value 'lumenna--place buffer)
                                        (lumenna--same-place-p place (plist-get (buffer-local-value 'lumenna--view buffer) :place))))
                                 (buffer-list))))
         (named (get-buffer name)))
    (cond (showing
           (with-current-buffer showing
             (unless (string-match-p (concat "\\`" (regexp-quote name) "\\(?:<[0-9]+>\\)?\\'") (buffer-name))
               (rename-buffer name t))
             (buffer-name)))
          ;; Another place's, or a list searched for by that name.
          ((and named (if (consp place) t (consp (buffer-local-value 'lumenna--place named))))
           (generate-new-buffer-name name))
          (t name))))

(declare-function lumenna-today "lumenna-day" ())
(declare-function lumenna-blocks-mode "lumenna-day" ())

(defun lumenna-open-place (place)
  "Open PLACE, as the app names it, in a buffer of its own: its screen's.
A buffer that shows it already is shown again."
  (if (equal place "Today")
      (lumenna-today)
    (let ((mode (pcase place ("Trash" #'lumenna-trash-mode) ("Review" #'lumenna-review-mode)
                  ("Blocks" #'lumenna-blocks-mode) ("Report" #'lumenna-report-mode)
                  ("Upcoming" #'lumenna-upcoming-mode) ("Weeks" #'lumenna-weeks-mode)
                  ("Ahead" #'lumenna-ahead-mode) (_ #'lumenna-tasks-mode)))
          (name (lumenna--place-buffer-name place)))
      (lumenna--show-screen name mode (list (list :Open place)))
      (setq lumenna--place place))))

;;;###autoload
(defun lumenna-tasks ()
  "List the open tasks."
  (interactive)
  (lumenna-open-place "Tasks"))

;;;###autoload
(defun lumenna--filter-prompt ()
  "What a filter is asked with: the filter's hint, then its name."
  (lumenna--prompt (lumenna-words :quick_add :filter_hint) (lumenna-words :quick_add :filter)))

(defun lumenna-search (query)
  "List the tasks matching QUERY, a filter such as \"#Work & overdue\".
\"search:\" followed by words looks through titles and notes.  TAB completes."
  (interactive (list (lumenna-read-line (lumenna--filter-prompt) "filter" nil 'lumenna-filter-history)))
  (lumenna--show-screen (lumenna--buffer-name query) #'lumenna-tasks-mode
                        (list (list :Open "Tasks") (list :Filter query))))

(defun lumenna-tasks-filter (query)
  "Filter this list by QUERY, in place of its own; empty for its own again."
  (interactive (list (lumenna-read-line (lumenna--filter-prompt) "filter"
                                        (let ((typed (plist-get lumenna--view :query))) (and typed (not (string-empty-p typed)) typed))
                                        'lumenna-filter-history)))
  (setq lumenna--filtered t)
  (lumenna-send (list :Filter query))
  (lumenna--follow))

;; A task's commands are the shared table's, which the core runs on the row
;; (`lumenna-press'); these are the keys.
(lumenna-define-command lumenna-act-put-in-block "put-in-block"
  "Put the task at point in a work block, for a sitting.")
(lumenna-define-command lumenna-act-move-to-project "move-to-project"
  "Move the task at point to another project; its subtasks follow.")
(lumenna-define-command lumenna-act-move-to-section "move-to-section"
  "Put the task at point under one of its project's sections, or under none.")
(lumenna-define-command lumenna-act-make-subtask "make-subtask"
  "Put the task at point under another.")
(lumenna-define-command lumenna-act-wait-for "wait-for"
  "Say the task at point cannot start until another is done.")
;; One Stop Waiting per task waited for: the row's own, so the person chooses.
(lumenna-define-command lumenna-act-duplicate "duplicate"
  "Copy the row at point right after it, nothing in the copy done or worked on.
A task with its subtasks, a project with everything in it, a block: of a day,
that day's alone.")
(lumenna-define-command lumenna-act-save-as-template "save-as-template"
  "Keep the row at point as a template, under a name asked for.
What it keeps is what \\[lumenna-act-duplicate] copies;
`lumenna-new-from-template' makes it again on another day.")
(lumenna-define-action lumenna-act-stop-waiting ("stop_waiting")
  "Stop the task at point waiting for one it waits for.")

;;;; One task

(defvar-local lumenna--task nil "The task this detail buffer shows.")

(define-derived-mode lumenna-task-mode lumenna-list-mode "Lumenna Task"
  "One task, a field per line: its form.  RET or e on a field changes it.
The other keys are the task's own actions, wherever point is.

\\{lumenna-task-mode-map}"
  (lumenna--mode-name '(group "task"))
  (setq-local lumenna--draw #'lumenna--task-rows)
  (setq-local lumenna--actions-function (lambda () (plist-get (lumenna--details-task) :offered)))
  (setq-local lumenna--activate (lambda (row)
                                  (if (plist-get row :line)
                                      (message "%s" (plist-get row :text))
                                    (lumenna-task-edit (plist-get row :field))))))

(defun lumenna--details ()
  "The details this buffer's screen shows."
  (or (plist-get lumenna--view :details) (lumenna--refusal :no_task)))

(defun lumenna--details-task ()
  "The task this buffer's screen shows, as the store has it."
  (plist-get (plist-get lumenna--view :details) :task))

(defun lumenna--form-field (key)
  "The task form's field KEY, a string, as the app gives it."
  (seq-find (lambda (field) (equal (plist-get field :key) key))
            (append (plist-get (lumenna--details) :form) nil)))

(defun lumenna--own-field (field fields)
  "What the person's own FIELD of a form says in FIELDS, nil for one of Lumenna's."
  (when (string-prefix-p "field:" (plist-get field :key))
    (plist-get (seq-find (lambda (own) (equal (plist-get own :name) (plist-get field :label)))
                         (append (plist-get fields :custom) nil))
               :text)))

(defun lumenna--field-value (field fields)
  "What FIELD of the form holds in FIELDS, as a line says it.
A choice of its own options (the priority, the section) is its option's words;
an empty field says so."
  (let* ((key (plist-get field :key))
         (value (or (lumenna--own-field field fields) (plist-get fields (intern (concat ":" key)))))
         (id (format "%s" (or value ""))))
    (cond
     ;; An empty field is said as the details' own lines say one.
     ((string-empty-p id) (lumenna-words :none_value))
     ((plist-get (seq-find (lambda (o) (equal (plist-get o :id) id))
                           (append (plist-get field :options) nil))
                 :title))
     (t id))))

(defun lumenna--task-rows ()
  "The task's details as rows: each field of its form, then what the details
list besides it in the core's words (its state, the rule it repeats by, what
it waits for), its notes, and its history last."
  (let* ((details (plist-get lumenna--view :details))
         (task (plist-get details :task))
         (fields (plist-get details :fields))
         (form (append (plist-get details :form) nil))
         ;; Known by the field, not its label: one of the person's own can be called Title.
         (row (lambda (title field value)
                (list :key field :title title :field field :value value :text (format "%s: %s" title value))))
         (shown (mapcar (lambda (field)
                          (funcall row (plist-get field :label) (plist-get field :key)
                                   (lumenna--field-value field fields)))
                        ;; The emoji is drawn beside a name where pictures are shown and never
                        ;; said: no line here holds it, and e still changes it.
                        (seq-remove (lambda (f) (member (plist-get f :key) '("notes" "emoji"))) form)))
         (notes (seq-find (lambda (f) (equal (plist-get f :key) "notes")) form))
         ;; Each line the details list, worded by the app; asked for about one task, on its
         ;; own screen, its history is never in a list.
         (said (cl-mapcar (lambda (line words)
                            (list :key (concat "about " (plist-get line :key)) :about (plist-get line :key)
                                  :text (plist-get words :text) :line t))
                          (append (plist-get details :lines) nil)
                          (append (plist-get lumenna--lines :details) nil)))
         (history (seq-filter (lambda (r) (equal (plist-get r :about) "history")) said)))
    (setq-local lumenna--empty nil)
    (if (null details)
        (list (lumenna-words :details :gone))
      (cons (format "%s: %s" (lumenna-word '(group "task")) (plist-get task :title))
            (append shown
                    (seq-difference said history)
                    (and notes (list (funcall row (plist-get notes :label) "notes"
                                              (lumenna--field-value notes fields))))
                    history)))))

(defun lumenna-task-show (id)
  "Show task ID, a field per line: a screen of its own, holding the task."
  (set-buffer (lumenna--show-screen (lumenna--buffer-name (lumenna-word '(group "task")) id) #'lumenna-task-mode
                                    (list (list :Details (list :Show id)))))
  (setq lumenna--task id)
  (let ((title (plist-get (lumenna--details-task) :title)))
    (when title (rename-buffer (lumenna--buffer-name (lumenna-word '(group "task")) title) t))))

;; The task form, wherever an action asks for it: a task's Edit Details, a
;; sitting's Edit Task Details.
(lumenna-define-form "task" "edit" (lambda (action) (lumenna-task-show (plist-get action :target))))
(lumenna-define-form "task" "edit_task" (lambda (action) (lumenna-task-show (plist-get action :target))))

;;;; Changing one field

;; What a field holds as its prompt opens is what the person changes.  Another
;; device's edit can come in while the prompt waits, so an answer left as it was
;; sends no value: sent, it would write the old one over that edit.

(defun lumenna--save-field (key value)
  "Set the field KEY, a string, to VALUE, and save what changed: the app's way.
Return nil once saved; refused, why, in the core's words, the task left as it
was."
  (let ((heard (list 'heard)))
    (let ((lumenna--heard heard))
      (lumenna-send (list :Details (list :Field (list :key key :value value))))
      (lumenna-send (list :Details "Save"))
      (lumenna--settle)
      (unless (lumenna--details-task) (lumenna--refusal '(word :details :gone)))
      (when (lumenna--true (plist-get (lumenna--details) :dirty))
        ;; Left typed in the app, it would be saved, and refused, with the next field.
        (lumenna-send (list :Details "Discard"))
        (lumenna--settle)
        (setq heard (string-join (cdr heard) " "))))
    (if (stringp heard)
        heard
      (when (cdr heard) (funcall lumenna-announce-function (cadr heard) (cddr heard)))
      nil)))

(defun lumenna--say-unchanged ()
  "Save with nothing typed: the app says that nothing changed."
  (lumenna-send (list :Details "Save"))
  (lumenna--settle))

(defun lumenna-task-edit (&optional key)
  "Change the field KEY of this task, a string, asked for if not given."
  (interactive)
  (let* ((form (append (plist-get (lumenna--details) :form) nil))
         (key (or key
                  (get-text-property (line-beginning-position) 'lumenna-field)
                  (let ((fields (lumenna--unique (mapcar (lambda (f) (cons (plist-get f :label) (plist-get f :key))) form))))
                    (cdr (assoc (completing-read (lumenna--prompt (lumenna-word :change)) fields nil t) fields)))
                  (lumenna--refusal :no_field)))
         (field (lumenna--form-field key))
         (fields (plist-get (lumenna--details) :fields))
         (now (or (lumenna--own-field field fields) (plist-get fields (intern (concat ":" key))))))
    (if (equal key "notes")
        (lumenna--edit-notes (lumenna--details-task))
      ;; Refused, asked again with why and the line as it was typed, as a setting is.
      (let ((typed now) (wrong t))
        (while wrong
          (setq typed (lumenna--read-task-field field typed (and (stringp wrong) wrong)))
          (setq wrong (if (equal (format "%s" (or typed "")) (format "%s" (or now "")))
                          (lumenna--say-unchanged)
                        (lumenna--save-field key typed))))))))

(defun lumenna--read-task-field (field now &optional wrong)
  "Read a new value for FIELD of the task form, which is NOW.
Dates and repetitions are phrases read by the core, as quick add reads them;
empty clears a field.  Each is asked in the form's words: its hint, then its
name; after WRONG, why the last answer was refused, if it was."
  (let ((prompt (lumenna--prompt wrong (plist-get field :hint) (plist-get field :label)))
        (example (plist-get field :example)))
    (pcase (plist-get field :key)
      ("project" (lumenna--read-project prompt now))
      ("labels" (string-join (completing-read-multiple prompt (lumenna--label-names) nil nil now) ", "))
      ;; A choice of the options the form gives it (the priority, the section of the
      ;; project the task is in), by their words.
      ((guard (and (equal (plist-get field :kind) "choice") (> (length (plist-get field :options)) 0)))
       (let* ((choices (lumenna--unique
                        (mapcar (lambda (o) (cons (plist-get o :title) (plist-get o :id)))
                                (append (plist-get field :options) nil))))
              (default (car (rassoc (format "%s" (or now "")) choices))))
         (cdr (assoc (completing-read (lumenna--with-default prompt default) choices nil t nil nil default)
                     choices))))
      (_ (if-let* ((syntax (plist-get field :syntax)))
             (lumenna-read-line prompt syntax now nil example)
           (read-from-minibuffer prompt now nil nil nil (and example (not (string-empty-p example)) example)))))))

(defun lumenna--label-names ()
  "Every label's name, from the places."
  (with-current-buffer (lumenna--home-buffer)
    (delq nil (mapcar (lambda (entry) (and (plist-get (plist-get entry :kind) :Place)
                                           (plist-get (plist-get (plist-get entry :kind) :Place) :Label)
                                           (plist-get entry :title)))
                      (append (plist-get lumenna--view :sidebar) nil)))))

(defun lumenna--read-project (prompt now)
  "Read a project, asking PROMPT: one of those the details offer.
NOW, the task's project, is the default.  Only an offered project is taken,
and typing finds one.  A project's level in the tree is its annotation, the
app's words where it changes, as an outline says it, never indentation alone."
  (let* ((offered (append (plist-get (lumenna--details) :projects) nil))
         (levels (mapcar (lambda (line) (plist-get line :level)) (append (plist-get lumenna--lines :projects) nil)))
         (options (cl-mapcar (lambda (option index) (append option (list :level (nth index levels))))
                             offered (number-sequence 0 (1- (length offered)))))
         ;; An archived project is offered to no task, but the one this task is in stays
         ;; on its list, or the field would lose it.
         (options (if (or (null now) (string-empty-p now) (seq-find (lambda (o) (equal (plist-get o :id) now)) options))
                      options
                    (append options (list (list :id now :title now :depth 0)))))
         (lines (lumenna--unique (mapcar (lambda (o) (cons (plist-get o :title) o)) options)))
         (completion-extra-properties
          (list :annotation-function
                (lambda (line)
                  (let ((level (plist-get (cdr (assoc line lines)) :level)))
                    (if (and level (not (string-empty-p level))) (concat "  " level) "")))))
         (default (car (seq-find (lambda (l) (equal (plist-get (cdr l) :id) now)) lines)))
         (picked (completing-read (lumenna--with-default prompt default) lines nil t nil nil default)))
    (if-let* ((option (cdr (assoc picked lines))))
        (plist-get option :id)
      now)))

(defvar-local lumenna--notes-was nil "The notes as this buffer opened on them.")

(defvar-keymap lumenna-notes-mode-map
  :doc "Keys while editing a task's notes.
C-c and a control character are a major mode's to bind, so editing notes is
a major mode of its own, as `log-edit-mode' is for a commit message."
  "C-c C-c" #'lumenna-notes-save
  "C-c C-k" #'lumenna-notes-cancel)

(define-derived-mode lumenna-notes-mode text-mode "Lumenna Notes"
  "Editing a task's notes.
\\<lumenna-notes-mode-map>\\[lumenna-notes-save] saves them; \\[lumenna-notes-cancel] leaves them as they were."
  (lumenna--mode-name :notes))

(defun lumenna--edit-notes (task)
  "Edit TASK's notes in a buffer of their own, as a commit message is edited.
The buffer is a screen of its own on the task, so it saves with the task's
buffer gone and over a connection made again.  Notes being typed already are
gone back to as they are."
  (let* ((id (plist-get task :id))
         (typing (seq-find (lambda (buffer)
                             (with-current-buffer buffer
                               (and (derived-mode-p 'lumenna-notes-mode) (equal lumenna--task id) (buffer-modified-p))))
                           (buffer-list)))
         (buffer (or typing
                     (generate-new-buffer (lumenna--buffer-name (lumenna-word :notes) (plist-get task :title))))))
    (unless typing
      (with-current-buffer buffer
        (lumenna-notes-mode)
        (setq lumenna--task id
              lumenna--opened-with (list (list :Details (list :Show id))))
        (lumenna--attach (prog1 lumenna--next-screen (cl-incf lumenna--next-screen)))
        (mapc #'lumenna-send lumenna--opened-with)
        (lumenna--settle)
        (setq lumenna--notes-was (or (plist-get (plist-get (lumenna--details) :fields) :notes) ""))
        (insert lumenna--notes-was)
        (goto-char (point-min))
        (set-buffer-modified-p nil)))
    (pop-to-buffer buffer)
    (message "%s" (format (lumenna-word :notes_for) (plist-get task :title) "C-c C-c" "C-c C-k"))))

(defun lumenna-notes-save ()
  "Save these notes to their task, and close them once they are saved.
Refused, or with no way to reach Lumenna, they stay to be saved again."
  (interactive)
  (let ((notes (buffer-substring-no-properties (point-min) (point-max))))
    (if (equal notes lumenna--notes-was)
        (lumenna-notes-cancel)
      (when-let* ((wrong (lumenna--save-field "notes" notes)))
        (user-error "%s" wrong))
      (lumenna--close-notes))))

(defun lumenna--close-notes ()
  "Close this notes buffer, which holds nothing unsaved that is wanted."
  (set-buffer-modified-p nil)
  (let ((buffer (current-buffer)))
    (quit-window t)
    ;; Shown in no window, `quit-window' closes some other one's.
    (when (buffer-live-p buffer) (kill-buffer buffer))))

(defun lumenna-notes-cancel ()
  "Leave the notes as they were."
  (interactive)
  (lumenna--close-notes)
  (message "%s" (lumenna-word :notes_unchanged)))

(defun lumenna-task-delete ()
  "Delete this task as the delete key does, and leave its buffer.
To the trash, or from the trash for one there already: the core's."
  (interactive)
  (let ((before (lumenna-actions)))
    (lumenna-press "delete")
    ;; Moved to the trash or out of it, what the task offers changed; refused or
    ;; let go, it is as it was.
    (unless (and (lumenna--details-task) (equal before (lumenna-actions)))
      (quit-window))))

;; Field rows carry the field as a text property too, so e finds it.
(add-hook 'lumenna-row-inserted-functions
          (lambda (start end row)
            (when (plist-get row :field)
              (put-text-property start end 'lumenna-field (plist-get row :field)))))

;;;; The trash

(define-derived-mode lumenna-trash-mode lumenna-list-mode "Lumenna Trash"
  "Deleted tasks.
RET or r restores one; d deletes it from the trash, asking first.  Erasing
one permanently, from every device's history, is never a key's: choose
it with \\[lumenna-act-at-point].

\\{lumenna-trash-mode-map}"
  (lumenna--mode-name '(command "go-trash"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  ;; The core's Enter (`open'): a trashed task restored.
  (setq-local lumenna--activate (lambda (_row) (lumenna-press "open"))))

;;;###autoload
(defun lumenna-trash ()
  "Show the trash: deleted tasks, to restore or delete."
  (interactive)
  (lumenna-open-place "Trash"))

;;;###autoload
(defun lumenna-history ()
  "Show what was done over the last two weeks, newest first."
  (interactive)
  (lumenna-open-place "History"))

;;;; Upcoming

(define-derived-mode lumenna-upcoming-mode lumenna-tasks-mode "Lumenna Upcoming"
  "The days ahead, today first: under each day its blocks, then the tasks due,
starting or with their deadline on it.  RET on a day shows it, and on a block
shows it on its day in hand, in the day's buffer; on a task, its details.

\\{lumenna-upcoming-mode-map}"
  (lumenna--mode-name '(command "go-upcoming"))
  (setq-local lumenna--activate #'lumenna--upcoming-activate))

(defun lumenna--upcoming-activate (row)
  "RET on ROW, the core's Enter (`open'): a task's form, else its day shown.
The app shows the day on this screen; here the day is a buffer of its own, so
this screen is put back on Upcoming, saying nothing, and the day's buffer does
what was done here, the app showing the day there with the block in hand."
  (lumenna-press "open")
  (when (equal (plist-get lumenna--view :place) "Today")
    (let ((key (lumenna--row-key row)))
      (let ((lumenna--heard (list 'heard)))
        (lumenna-send (list :Open "Upcoming"))
        (lumenna--settle))
      (let ((lumenna--heard (list 'heard)))
        (with-current-buffer (lumenna-today)
          (lumenna-send (list :Open "Upcoming"))
          (lumenna-send (list :KeyOn (vector (list :Row key) "open")))
          (lumenna--settle))))))

;;;###autoload
(defun lumenna-upcoming ()
  "Show the days ahead, today first: each day's blocks, then its tasks."
  (interactive)
  (lumenna-open-place "Upcoming"))

;;;; Weeks and Months

(define-derived-mode lumenna-weeks-mode lumenna-list-mode "Lumenna Weeks"
  "A week or a month by its days, a quarter by its weeks, or a year by its
months, each with what is planned in it.  RET on a day shows it in the day's
buffer, and on a week or a month shows that here.

\\{lumenna-weeks-mode-map}"
  (lumenna--mode-name '(command "go-weeks"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  (setq-local lumenna--activate #'lumenna--weeks-activate))

(defun lumenna--weeks-activate (_row)
  "RET on a row, the core's Enter (`open'): a week or a month shown, or a day.
The app shows the day on this screen; here the day is a buffer of its own, so
this screen is put back where it was, saying nothing, and the day's buffer goes
to that day."
  (lumenna-press "open")
  (when-let* (((equal (plist-get lumenna--view :place) "Today"))
              (date (plist-get (plist-get lumenna--view :day) :date)))
    (let ((lumenna--heard (list 'heard)))
      (lumenna-send (list :Open "Weeks"))
      (lumenna--settle)
      (with-current-buffer (lumenna-today)
        (lumenna-send (list :Day "Ask"))
        (lumenna--settle)
        (lumenna-send (list :Answer (list :answer "text" :text date)))
        (lumenna--settle)))))

(defun lumenna--weeks-press (id)
  "Run the app's command ID with the row at point in hand.
Moving point says nothing to the app, and the month or year shown is the one
that row is in."
  (lumenna--hold (lumenna--row-here))
  (lumenna-send (list :Key id))
  (lumenna--follow))

(defun lumenna-weeks-week ()
  "Show the week with the day in hand."
  (interactive)
  (lumenna--weeks-press "show-week"))

(defun lumenna-weeks-month ()
  "Show the month with the day in hand."
  (interactive)
  (lumenna--weeks-press "show-month"))

(defun lumenna-weeks-quarter ()
  "Show the quarter with the day in hand."
  (interactive)
  (lumenna--weeks-press "show-quarter"))

(defun lumenna-weeks-year ()
  "Show the year with the day in hand."
  (interactive)
  (lumenna--weeks-press "show-year"))

;;;###autoload
(defun lumenna-weeks ()
  "Show a week, a month, a quarter or a year, and what is planned in it."
  (interactive)
  (lumenna-open-place "Weeks"))

;;;###autoload
(defun lumenna-ahead ()
  "Show how full the weeks ahead are, what would be late, and when each project
would be done."
  (interactive)
  (lumenna-open-place "Ahead"))

;;;###autoload
(defun lumenna-review ()
  "Show what is due for a second look: the projects due for review, and the
tasks the planner asks about."
  (interactive)
  (lumenna-open-place "Review"))

;;;; The time report

(define-derived-mode lumenna-report-mode lumenna-list-mode "Lumenna Time Report"
  "What sittings logged over the last weeks, by week, project and label.
Each heading folds its totals (TAB); a total has no actions.

\\{lumenna-report-mode-map}"
  (lumenna--mode-name '(command "go-report"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  ;; The core's Enter (`open'): a heading folds; a total runs nothing, in the app's words.
  (setq-local lumenna--activate (lambda (_row) (lumenna-press "open"))))

;;;###autoload
(defun lumenna-report ()
  "Show the time report: what sittings logged, beside the estimates."
  (interactive)
  (lumenna-open-place "Report"))

;;;; Menus

(lumenna-define-keys lumenna-tasks-mode
  (:task_at_point
   ("RET" :open_or_fold lumenna-activate)
   ("c" (kinds "mark_done" "mark_not_done") lumenna-act-done)
   ("e" (command "open-task") lumenna-act-edit)
   ("b" (command "put-in-block") lumenna-act-put-in-block)
   ("m" (command "move-to-project") lumenna-act-move-to-project)
   ;; Beside m: a section is a place within the project m moves to.
   ("M" (command "move-to-section") lumenna-act-move-to-section)
   ("s" (command "make-subtask") lumenna-act-make-subtask)
   ("t" (command "move-to-top") lumenna-act-move-to-top)
   ("w" (command "wait-for") lumenna-act-wait-for)
   ("W" (command "stop-waiting") lumenna-act-stop-waiting)
   ("R" (kinds "reminders") lumenna-act-reminders)
   ("D" (command "duplicate") lumenna-act-duplicate)
   ("K" (command "save-as-template") lumenna-act-save-as-template)
   ("d" (command "trash-task") lumenna-act-delete))
  (:this_list
   ("a" :add_task lumenna-add)
   ("/" :filter_list lumenna-tasks-filter)))

(lumenna-define-keys lumenna-task-mode
  (:this_task
   ("e" :change_field lumenna-task-edit)
   ("c" (kinds "mark_done" "mark_not_done") lumenna-act-done)
   ("b" (command "put-in-block") lumenna-act-put-in-block)
   ("m" (command "move-to-project") lumenna-act-move-to-project)
   ("M" (command "move-to-section") lumenna-act-move-to-section)
   ("s" (command "make-subtask") lumenna-act-make-subtask)
   ("t" (command "move-to-top") lumenna-act-move-to-top)
   ("w" (command "wait-for") lumenna-act-wait-for)
   ("W" (command "stop-waiting") lumenna-act-stop-waiting)
   ("R" (kinds "reminders") lumenna-act-reminders)
   ("D" (command "duplicate") lumenna-act-duplicate)
   ("K" (command "save-as-template") lumenna-act-save-as-template)
   ("d" (kinds "delete" "delete_for_good") lumenna-task-delete)))

(lumenna-define-keys lumenna-upcoming-mode
  ((group "lists")
   ("RET" (kinds "show_day" "edit") lumenna-activate)))

(declare-function lumenna-day-previous "lumenna-day" ())
(declare-function lumenna-day-next "lumenna-day" ())
(declare-function lumenna-day-today "lumenna-day" ())
(declare-function lumenna-day-go-to "lumenna-day" ())

(lumenna-define-keys lumenna-weeks-mode
  ((command "go-weeks")
   ("RET" (kinds "show_day") lumenna-activate)
   ("[" (command "previous-day") lumenna-day-previous)
   ("]" (command "next-day") lumenna-day-next)
   ("t" (command "go-to-now") lumenna-day-today)
   ("j" (command "go-to-day") lumenna-day-go-to)
   ("w" (command "show-week") lumenna-weeks-week)
   ("m" (command "show-month") lumenna-weeks-month)
   ("Q" (command "show-quarter") lumenna-weeks-quarter)
   ("y" (command "show-year") lumenna-weeks-year)
   ("H" (command "print") lumenna-print)
   ("V" :show_drawing lumenna-drawing)))

;;;; The review

(define-derived-mode lumenna-review-mode lumenna-list-mode "Lumenna Review"
  "The projects due for review, then the tasks the planner asks about.
RET on a project opens it, on a task its details; v marks a project reviewed,
q answers a task's question.

\\{lumenna-review-mode-map}"
  (lumenna--mode-name '(command "go-review"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  (setq-local lumenna--activate #'lumenna--activate-or-go))

(define-derived-mode lumenna-ahead-mode lumenna-list-mode "Lumenna Looking Ahead"
  "How full today and the weeks ahead are, what would be late, and when each
project and each task with subtasks would be done.  RET on a project opens it,
on a task its details.

\\{lumenna-ahead-mode-map}"
  (lumenna--mode-name '(command "go-ahead"))
  (setq-local lumenna--draw #'lumenna--list-rows)
  (setq-local lumenna--activate #'lumenna--activate-or-go))

(defun lumenna--activate-or-go (_row)
  "RET on a row, the core's Enter (`open'): a task's details, or a project opened.
The app opens the project on this screen; here every place is a buffer of its
own, so this screen is put back where it was, saying nothing."
  (let ((here (current-buffer)) (home lumenna--place))
    (lumenna-press "open")
    ;; A task's details are current now, their buffer's own.
    (when-let* (((eq here (current-buffer)))
                (place (plist-get lumenna--view :place))
                ((not (equal place home))))
      (let ((lumenna--heard (list 'heard)))
        (lumenna-send (list :Open home))
        (lumenna--settle))
      (lumenna-open-place place))))

(lumenna-define-command lumenna-act-reconsider "reconsider"
  "Answer the planner's question about the task at point.
Keep it, drop it, or make it less often.")
(lumenna-define-command lumenna-act-mark-reviewed "mark-reviewed"
  "Mark the project at point reviewed, until its interval comes round.")
(lumenna-define-action lumenna-act-review-every ("review_every")
  "Set how often the project at point comes up for review.")

(lumenna-define-keys lumenna-review-mode
  (:project_at_point
   ("v" (command "mark-reviewed") lumenna-act-mark-reviewed)
   ("i" (kinds "review_every") lumenna-act-review-every))
  (:task_at_point
   ("q" (command "reconsider") lumenna-act-reconsider)
   ("c" (kinds "mark_done" "mark_not_done") lumenna-act-done)
   ("d" (command "trash-task") lumenna-act-delete)))

(lumenna-define-keys lumenna-trash-mode
  (:task_at_point
   ("r" (command "restore-task") lumenna-act-restore)
   ("d" (command "erase-task") lumenna-act-delete)))

(provide 'lumenna-tasks)

;;; lumenna-tasks.el ends here
