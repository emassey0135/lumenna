;;; lumenna.el --- Tasks and a day planner, for Emacs -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0
;; Author: Elijah Massey
;; Version: 0.1.0
;; Package-Requires: ((emacs "29.1"))
;; Keywords: calendar, outlines, convenience
;; URL: https://github.com/emassey0135/lumenna

;;; Commentary:

;; Lumenna's Emacs client: the same tasks, projects, labels, filters, blocks
;; and devices as every other Lumenna app, in ordinary Emacs buffers.
;;
;; It draws Lumenna's app, which every other client draws too: the app runs in
;; `lum rpc' (or in the sync daemon or a desktop app, over its socket), and
;; each Lumenna buffer is one of its screens.  A buffer sends what the person
;; did, and the app answers with the screen as it now is -- its rows worded,
;; the row in hand, the question an action asks -- through the built-in
;; `jsonrpc.el'.  Nothing here decides which row is in hand after a change,
;; what an action asks, or what a list says: that is the app's, and an Emacs
;; that decided any of it would drift from the phone.
;;
;; Every screen is a read-only buffer, one item per line, said in words: the
;; line is what any speech system reads, so Emacsvox, Emacspeak and speechd-el
;; all work with nothing more.  Faces mark done, overdue and the like, and
;; `lumenna-voice' maps them to voices where Emacspeak or Emacsvox are loaded;
;; `lumenna-emacsvox' adds semantic facts for Emacsvox's aural presentation.
;;
;; Start with M-x lumenna.  In any Lumenna buffer, ? lists every key it has,
;; and RET on one runs it.

;;; Code:

(require 'cl-lib)
(require 'derived)
(require 'easymenu)
(require 'jsonrpc)
(require 'outline)
(require 'subr-x)
(require 'time)

(defgroup lumenna nil
  "Tasks and a day planner."
  :group 'applications
  :prefix "lumenna-")

(defcustom lumenna-lum-program "lum"
  "The `lum' program, by name on variable `exec-path' or by its full path."
  :type 'string)

(defcustom lumenna-profile nil
  "The profile directory, or nil for the one `lum' uses by default.
Like `lum', the environment variable LUMENNA_PROFILE is honoured when this
is nil."
  :type '(choice (const :tag "The default" nil) directory))

(defcustom lumenna-announce-function #'lumenna--message
  "How what the app says is said.
Called with its first sentence and a list of the rest."
  :type 'function)

(defvar lumenna-row-inserted-functions nil
  "Called with START, END and the row, after each row's line is inserted.")

(defvar lumenna-connected-hook nil
  "Run once a connection to the server is open and checked.")

(defvar lumenna-changed-functions nil
  "Called with the action and nil just before what an action did is said.
The action is `SUBJECT/KIND', such as \"task/mark_done\": what
`lumenna-voice' and `lumenna-emacsvox' key their sounds on.")

(defvar lumenna-turned-functions nil
  "Called with each turn, once its buffers are drawn: for what comes by itself,
such as a pairing's words to compare.")

(defvar lumenna-followed-hook nil
  "Run in a buffer once the app has done what the person asked of it there.
What the app opened by itself -- a proposal, a reminder list -- is opened
from here, in a buffer of its own.")

(defvar lumenna-happened-functions nil
  "Called with each thing that happens in Lumenna, on whichever device, a plist.
Its `:event' is what happened, as `lum hook add --when' names them:
\"task-completed\", \"block-started\".  Its `:task' or `:block' is what it
happened to, as `lum --json' writes one, and its `:facts' name the `:title', the
`:date' and the like as text.  Called while Emacs is connected, for what happens
from then on; one that signals an error is reported, and stops no other.

This device's own hooks, which do a thing with nothing written in Elisp, are
in Settings, under Hooks.")

(defcustom lumenna-happened-ahead 10
  "How many minutes before a block starts it is told of as upcoming."
  :type 'natnum)

(defvar lumenna-notify-functions nil
  "Called with a text one of this device's hooks shows, after it is said.")

(defface lumenna-heading '((t :inherit bold))
  "A list's heading.")

(defface lumenna-done '((t :inherit shadow :strike-through t))
  "A finished task.")

(defface lumenna-overdue '((t :inherit warning))
  "A task past its due date.")

(defface lumenna-quiet '((t :inherit shadow))
  "Something worth less attention: free time, an archived project.")

(defface lumenna-now '((t :inherit bold))
  "The line marking now, in a day.")

(defface lumenna-running '((t :inherit success))
  "A sitting whose timer is running.")

(defface lumenna-priority-1 '((t :inherit error))
  "A task of priority 1, the highest.")

(defface lumenna-priority-2 '((t :inherit warning))
  "A task of priority 2.")

(defface lumenna-priority-3 '((t :inherit font-lock-keyword-face))
  "A task of priority 3.")

(defconst lumenna-contract 1
  "The JSON shapes this client was written against.")

(defvar lumenna--connection nil
  "The open `jsonrpc-process-connection', or nil.")

(defvar lumenna--words nil
  "Every fixed word this client draws, the core's, once asked: `app.words'.")

(defun lumenna-profile-directory ()
  "The profile directory, by the rule `lum' itself uses."
  (or lumenna-profile
      (let ((explicit (getenv "LUMENNA_PROFILE")))
        (and explicit (not (string-empty-p explicit)) explicit))
      (pcase system-type
        ('darwin (expand-file-name "~/Library/Application Support/lumenna"))
        ('windows-nt (expand-file-name "lumenna/data" (getenv "LOCALAPPDATA")))
        (_ (let ((data (getenv "XDG_DATA_HOME")))
             (expand-file-name
              "lumenna"
              ;; As the `directories' crate does, a relative one is ignored.
              (if (and data (file-name-absolute-p data)) data "~/.local/share")))))))

(defun lumenna--socket ()
  "The sync daemon's socket, when there is a file for it."
  (unless (eq system-type 'windows-nt)
    (let ((socket (expand-file-name "lumenna.sock" (lumenna-profile-directory))))
      (and (file-exists-p socket) socket))))

(defun lumenna--open-process ()
  "A process speaking the surface.
The daemon's socket if it answers, else a `lum rpc' of its own."
  (or (when-let* ((socket (lumenna--socket)))
        ;; A socket left by a daemon that died does not answer; then spawn.
        (ignore-errors
          ;; UTF-8, as Eglot opens its connections: Emacs 30's jsonrpc makes it binary
          ;; itself, but Emacs 29's reads what arrives as text, and on binary its JSON
          ;; parser met a raw byte's internal form (a 0xC1 lead) in the first non-ASCII
          ;; character, a reminder's dash.
          (make-network-process
           :name "lumenna" :family 'local :service socket
           :coding 'utf-8-emacs-unix :noquery t)))
      (let ((program (executable-find lumenna-lum-program)))
        (unless program
          (user-error "Cannot find `%s'; install Lumenna or set `lumenna-lum-program'"
                      lumenna-lum-program))
        (make-process
         :name "lumenna"
         :command (append (list program)
                          (and lumenna-profile (list "--profile" (expand-file-name lumenna-profile)))
                          (list "rpc"))
         :connection-type 'pipe
         :coding 'utf-8-emacs-unix
         :noquery t
         :stderr (get-buffer-create " *lumenna rpc stderr*")))))

(defvar lumenna--screens (make-hash-table)
  "The buffers drawing each screen open, by its number.")

(defun lumenna--connection ()
  "The connection, opened and checked if it is not already."
  (unless (and lumenna--connection (jsonrpc-running-p lumenna--connection))
    (let ((connection (make-instance 'jsonrpc-process-connection
                                     :name "lumenna"
                                     :process (lumenna--open-process)
                                     :notification-dispatcher #'lumenna--notified)))
      (let ((server (jsonrpc-request connection 'initialize nil)))
        (unless (equal (plist-get server :contract) lumenna-contract)
          (jsonrpc-shutdown connection)
          (user-error "This client reads version %s of Lumenna's data and `lum' speaks version %s; update whichever is older"
                      lumenna-contract (plist-get server :contract))))
      ;; Every fixed word this client draws, the core's, before anything is drawn.
      (setq lumenna--words (jsonrpc-request connection 'app.words (list :capitals "Title" :device "Computer")))
      ;; The buffers of a connection that went (a daemon restarted, a `lum rpc' gone)
      ;; draw screens the new app has never had.
      (let ((left (lumenna--leave-screens)))
        (setq lumenna--connection connection)
        (clrhash lumenna--screens)
        (setq lumenna--clock nil)
        (lumenna--follow-clock)
        ;; What pairing's sentences call this device, which finds others on its network.
        (jsonrpc-notify connection 'app.send (list :screen 0 :event (list :PairingAs (list :called (plist-get lumenna--words :this_device) :nearby t))))
        ;; A service is signed in to in the browser `browse-url' opens.
        (jsonrpc-notify connection 'app.send (list :screen 0 :event (list :Abilities (list :browser "to_a_port"))))
        (setq lumenna--following nil)
        (lumenna--follow-happenings)
        (lumenna--reopen-screens left))
      (lumenna--start-ticking)
      (run-hooks 'lumenna-connected-hook)))
  lumenna--connection)

(defvar lumenna--following nil
  "What the server was last asked to tell of: `(HAPPENED AHEAD)'.")

(defun lumenna--follow-happenings ()
  "Ask to be told what happens, while there is a function for it to be told to.
And for what this device's hooks show, where no other process runs them."
  (let ((wanted (list (and lumenna-happened-functions t) lumenna-happened-ahead)))
    (unless (equal wanted lumenna--following)
      (setq lumenna--following wanted)
      (jsonrpc-async-request lumenna--connection 'hook.follow
                             (list :notify t :happened (if (car wanted) t :json-false)
                                   :ahead (number-to-string (cadr wanted)))
                             ;; An older `lum' has no hooks, and that is no matter here.
                             :success-fn #'ignore :error-fn #'ignore :timeout-fn #'ignore))))

(defun lumenna--happened (event)
  "Call each of `lumenna-happened-functions' with EVENT.
One that signals an error stops no other."
  (lumenna--tell 'lumenna-happened-functions event))

(defun lumenna--tell (hook given)
  "Call each function of HOOK with GIVEN.
One that signals an error stops no other."
  (run-hook-wrapped hook
                    (lambda (function)
                      (condition-case err (funcall function given)
                        (error (message "%s: %s" function (error-message-string err))))
                      nil)))

(defun lumenna--hook-shows (text)
  "Say TEXT, which one of this device's hooks shows, and pass it on.
Each of `lumenna-notify-functions' is called with it.  One that signals an
error stops no other."
  (funcall lumenna-announce-function text nil)
  (lumenna--tell 'lumenna-notify-functions text))

(defun lumenna--leave-screens ()
  "Ready the buffers drawing screens for a new connection, and return them.
A buffer that opened a screen, or the places' screen, is kept to open it
again; one drawing what the app opened on another's (a proposal, a reminder
list) is closed, since the new app has not opened it.  Called while no
connection runs, so closing tells no app."
  (let (kept)
    (dolist (buffer (buffer-list))
      (when (buffer-live-p buffer)
        (with-current-buffer buffer
          (when lumenna--screen
            (if (or lumenna--opened-with (= lumenna--screen 0))
                (push buffer kept)
              (kill-buffer buffer))))))
    (nreverse kept)))

(defvar lumenna--reopening nil
  "Whether screens are being opened again: drawn once they are as they were.")

(defun lumenna--reopen-screens (buffers)
  "Draw BUFFERS' screens again over the new connection, as each was.
Each is opened as it was, then filtered and moved to the day it showed, and
drawn once with point left on its row: a connection made again, which a timer
does by itself, moves nothing the person was reading, and says nothing."
  (when buffers
    (let ((lumenna--reopening t) (lumenna--heard (list 'heard)) moved)
      (dolist (buffer buffers)
        (when (buffer-live-p buffer)
          (with-current-buffer buffer
            (push (cons buffer (lumenna--moved-with)) moved)
            (setq lumenna--view nil)
            (lumenna--attach lumenna--screen)
            (dolist (event lumenna--opened-with) (lumenna-send event)))))
      ;; Still first: a day is gone to only once the new app has the store.
      (lumenna--settle)
      (pcase-dolist (`(,buffer . ,events) moved)
        (with-current-buffer buffer
          (dolist (event events) (lumenna-send event))))
      (lumenna--settle))
    (dolist (buffer buffers)
      (when (buffer-live-p buffer)
        (with-current-buffer buffer
          (unless lumenna--view
            ;; Nothing sent there, or drawn as it was: no turn came for it.
            (let ((shown (jsonrpc-request lumenna--connection 'app.view (list :screen lumenna--screen))))
              (setq lumenna--view (plist-get shown :view) lumenna--lines (plist-get shown :lines))))
          ;; Landed already, so point is left where it is.
          (setq lumenna--landed (lumenna--landing))
          (lumenna--redraw))))))

(defun lumenna--moved-with ()
  "The events that bring this buffer's screen from how it opened to what it shows.
The filter typed over its list, and the day its days were moved to."
  (let ((day (plist-get lumenna--view :day))
        (query (plist-get lumenna--view :query)))
    (append
     (and lumenna--filtered query (list (list :Filter query)))
     (and day (not (lumenna--true (plist-get day :today)))
          (list (list :Day "Ask") (list :Answer (list :answer "text" :text (plist-get day :date))))))))

(defvar lumenna--clock nil
  "The clock the app was last told: `24' or `12'.
As `display-time-24hr-format' had it.")

(defun lumenna--follow-clock ()
  "Tell the app Emacs's clock, the mode line's, when it has changed."
  (let ((clock (if display-time-24hr-format '24 '12)))
    (unless (eq clock lumenna--clock)
      (setq lumenna--clock clock)
      (jsonrpc-notify lumenna--connection 'app.clock (list :twenty_four (if (eq clock '24) t :json-false))))))

(defvar lumenna-disconnected-hook nil
  "Run once the connection to the server is closed by `lumenna-disconnect'.
For what would otherwise open it again: the reminders' timer.")

(defun lumenna-disconnect ()
  "Close the connection to Lumenna, if one is open."
  (interactive)
  (lumenna--stop-ticking)
  (run-hooks 'lumenna-disconnected-hook)
  (clrhash lumenna--screens)
  (when lumenna--connection
    (ignore-errors (jsonrpc-shutdown lumenna--connection))
    (setq lumenna--connection nil)))

(defun lumenna--error-message (err)
  "The core's sentence from a `jsonrpc-error' ERR."
  (or (cdr (assq 'jsonrpc-error-message (cdr err))) (format "%s" err)))

(defun lumenna--params (params)
  "PARAMS, a plist, with nil values left out.
The server reads a missing key as absent, where a null would sometimes be
read as a value."
  (let (out)
    (while params
      (unless (null (cadr params))
        (setq out (append out (list (car params) (cadr params)))))
      (setq params (cddr params)))
    (or out (make-hash-table))))

(defun lumenna-call (method &rest params)
  "Call METHOD with PARAMS, a plist, and return the result.
A refusal is a `user-error' carrying the core's own sentence."
  (condition-case err
      (jsonrpc-request (lumenna--connection) (intern method) (lumenna--params params)
                       :timeout 30)
    (jsonrpc-error (user-error "%s" (lumenna--error-message err)))))

(defun lumenna-say (result)
  "Say RESULT's announcement and notices: what a method that is not the app's said."
  (funcall lumenna-announce-function
           (or (plist-get result :announcement) "")
           (append (plist-get result :notices) nil)))

(defun lumenna--message (announcement notices)
  "Show ANNOUNCEMENT and NOTICES in the echo area.
Every speech system reads the echo area."
  (let ((text (string-join (seq-remove #'string-empty-p (cons announcement notices)) ". ")))
    (unless (string-empty-p text)
      (message "%s" text))))

(defun lumenna--true (value)
  "Whether a JSON VALUE is true; false arrives as `:json-false'."
  (eq value t))

(defun lumenna--notified (_connection method params)
  "Handle notification METHOD with PARAMS from the server."
  (pcase method
    ('lumenna/turn (lumenna--turned params))
    ;; Once what the server is saying has been read: a function of the person's may ask it more.
    ('lumenna/happened (run-at-time 0 nil #'lumenna--happened params))
    ('lumenna/notify (run-at-time 0 nil #'lumenna--hook-shows (plist-get params :text)))
    ;; Another process wrote: the app takes it in, and its turns redraw.
    ('lumenna/changed (run-at-time 0 nil #'lumenna--tick))))

;;;; The core's words

;; Every fixed word a Lumenna buffer shows -- a heading, a prompt, a key's
;; description, a buffer's name -- is the core's (`ShellWords'), asked for once
;; as the connection opens: in Title Case, as Emacs's menus are, and as a
;; computer calls itself.  Nothing here is worded in Elisp, so what Emacs says
;; is what every other app says.

(defun lumenna-words (&rest path)
  "The core's words, or the one at PATH into them: (lumenna-words :or).
Asked for with the connection, which is opened if it is not."
  (unless lumenna--words (lumenna--connection))
  (let ((value lumenna--words))
    (dolist (key path value) (setq value (plist-get value key)))))

(defun lumenna--titled (records id key)
  "The title of the one of RECORDS whose KEY is ID."
  (plist-get (seq-find (lambda (one) (equal (plist-get one key) id)) (append records nil)) :title))

(defun lumenna--any-of (titles)
  "TITLES as one name, the last joined by the core's or: \"Archive or Unarchive\"."
  (if (cdr titles)
      (format "%s %s %s" (string-join (butlast titles) ", ") (lumenna-words :or) (car (last titles)))
    (car titles)))

(defun lumenna-word (spec)
  "The core's word that SPEC names.
A keyword is one of Emacs's own (`:next_line'); (word KEY...) a path into
every word, (word :places); (command ID) a command's name, (command \"undo\");
\(group ID) a heading of the shared keys; (kinds KIND...) the names of the row
actions of those kinds, as one."
  (pcase spec
    ((pred keywordp) (lumenna-words :emacs spec))
    (`(word . ,path) (apply #'lumenna-words path))
    (`(command ,id) (lumenna--titled (lumenna-words :commands) id :id))
    (`(group ,id) (lumenna--titled (lumenna-words :key_groups) id :id))
    (`(kinds . ,kinds)
     (lumenna--any-of (mapcar (lambda (kind) (lumenna--titled (lumenna-words :action_titles) kind :kind)) kinds)))
    (_ (error "Not a word: %S" spec))))

(defun lumenna--name ()
  "What Lumenna is called."
  (lumenna-words :metadata :name))

(defun lumenna--buffer-name (&rest parts)
  "A buffer's name from Lumenna's and PARTS, words: \"*Lumenna: Tasks*\"."
  (format "*%s*" (string-join (cons (lumenna--name) parts) ": ")))

(defun lumenna--mode-name (&rest specs)
  "Name this buffer's mode after Lumenna and SPECS' words, once they are known.
A mode turned on before any connection keeps its own name."
  (when lumenna--words
    (setq mode-name (string-join (cons (lumenna--name) (mapcar #'lumenna-word specs)) " "))))

(defun lumenna--refusal (spec &rest parts)
  "Refuse in SPEC's words, PARTS put in its places."
  (user-error "%s" (apply #'format (lumenna-word spec) parts)))

;;;; The app's screens

;; Each Lumenna buffer draws one of the app's screens, its own place, row in
;; hand and question; a buffer opened from another -- a proposal from a day --
;; draws the same screen.  Screen 0 is the places' buffer, `*Lumenna*'.

(defvar lumenna--next-screen 1
  "The number the next screen takes.")

(defvar-local lumenna--screen nil
  "The app's screen this buffer draws.")

(defvar-local lumenna--opened-with nil
  "The events that opened this buffer's screen.
Sent again over a new connection.")

(defvar-local lumenna--filtered nil
  "Whether a filter was typed over this buffer's list since it opened.")

(defvar-local lumenna--view nil
  "What the app last showed on this buffer's screen.")

(defvar-local lumenna--lines nil
  "That view's lines, in the core's words.")

(defvar-local lumenna--draw nil
  "A function of no arguments giving this buffer's (HEADING . ROWS), from its view.")

(defvar-local lumenna--held nil
  "Which side list this buffer lists, as the view names its row in hand:
`:sidebar_held', `:reminders_held' or `:devices_held'.  Nil for the screen's
own list.")

(defvar-local lumenna--landed nil
  "The landing count point last went to the row in hand for.")

(defvar-local lumenna--empty nil
  "What this list says when it has nothing in it: the listing's own `empty'.")

(defvar-local lumenna--source nil
  "For a buffer that is not one of the app's, a function of no arguments
returning (HEADING . ROWS): a list of keys, the reminders due.")

(defun lumenna--buffers-of (screen)
  "The live buffers drawing SCREEN."
  (seq-filter #'buffer-live-p (gethash screen lumenna--screens)))

(defun lumenna--attach (screen)
  "Draw SCREEN in this buffer, beside any other buffer drawing it."
  (setq lumenna--screen screen)
  (puthash screen (append (lumenna--buffers-of screen) (list (current-buffer))) lumenna--screens)
  (add-hook 'kill-buffer-hook #'lumenna--detach nil t))

(defun lumenna--detach ()
  "This buffer no longer draws its screen; the last to go closes it."
  (when-let* ((screen lumenna--screen))
    (let ((left (remq (current-buffer) (lumenna--buffers-of screen))))
      (if left
          (puthash screen left lumenna--screens)
        (remhash screen lumenna--screens)
        (when (and (/= screen 0) lumenna--connection (jsonrpc-running-p lumenna--connection))
          (ignore-errors (jsonrpc-notify lumenna--connection 'app.close (list :screen screen))))))))

(defun lumenna-send (event &optional screen)
  "Send EVENT, something the person did, to SCREEN or this buffer's.
EVENT is the app's in its JSON shape: \"Undo\", (:Focus ID),
\(:Answer (:answer \"yes\")).  Its turns come back as the app makes them."
  (jsonrpc-notify (lumenna--connection) 'app.send
                  (list :screen (or screen lumenna--screen 0) :event event)))

(defvar lumenna--patience 30
  "How many seconds a command waits for the app before it says it is still at work.")

(defvar-local lumenna--awaited nil
  "The timer that follows this buffer's screen once a slow app is still.")

(defun lumenna--settle ()
  "Wait until the app is still: everything sent done, every turn drawn.
Still at work after `lumenna--patience', it says so as a `user-error', for
the screen is as it was and nothing may be made of it.  What was sent stays
sent, never again; what it opens is followed when the app is still."
  (let ((connection (lumenna--connection))
        (deadline (+ (float-time) lumenna--patience)))
    (while (not (lumenna--true (jsonrpc-request connection 'app.still nil :timeout 30)))
      (when (>= (float-time) deadline)
        (when lumenna--screen (lumenna--await connection))
        (user-error "%s" (lumenna-word :still_working)))
      (accept-process-output nil 0.01))))

(defun lumenna--await (connection)
  "Follow this buffer's screen once the app over CONNECTION is still.
A question it asks by then is asked, though its command has long returned."
  (unless (and lumenna--awaited (memq lumenna--awaited timer-list))
    (let ((buffer (current-buffer)))
      (setq lumenna--awaited
            (run-at-time 0.25 nil
                         (lambda ()
                           (when (and (buffer-live-p buffer) (eq connection lumenna--connection)
                                      (jsonrpc-running-p connection))
                             (with-current-buffer buffer
                               (if (lumenna--true (jsonrpc-request connection 'app.still nil :timeout 30))
                                   (lumenna--when-minibuffer-free
                                    (lambda () (when (buffer-live-p buffer) (with-current-buffer buffer (lumenna--follow t)))))
                                 (lumenna--await connection))))))))))

(defvar lumenna--acting nil
  "The action whose sentence is still to come, as `SUBJECT/KIND'.")

(defvar lumenna--heard nil
  "While bound to a list, what turns say is kept there instead of said.")

(defvar lumenna--refused nil
  "While bound to a list, why a turn refuses is kept there instead of said.")

(defun lumenna--turned (turn)
  "Draw TURN in every buffer drawing its screen, then say what it says."
  (let ((screen (plist-get turn :screen)))
    (dolist (buffer (lumenna--buffers-of screen))
      (with-current-buffer buffer
        (setq lumenna--view (plist-get turn :view)
              lumenna--lines (plist-get turn :lines))
        (lumenna--redraw)))
    (dolist (file (append (plist-get turn :files) nil))
      ;; Where to keep it is asked after the process filter has returned.
      (run-at-time 0 nil #'lumenna--when-minibuffer-free #'lumenna--save-file file))
    (dolist (opening (append (plist-get turn :opening) nil))
      ;; A browser starting is not waited for by the process filter.
      (run-at-time 0 nil #'lumenna--open-outside opening))
    (let ((said (append (plist-get turn :said) nil))
          (kept (or lumenna--heard (and (lumenna--true (plist-get turn :refused)) lumenna--refused))))
      (when (and said kept)
        (setcdr (last kept) said)
        (setq said nil))
      (when said
        (cond ((not (seq-empty-p (plist-get turn :notices)))
               ;; A notice is a reminder come due: what is said is it, with its sound.
               ;; Every turn carries the list, an empty vector when there is none.
               (run-hook-with-args 'lumenna-changed-functions "reminder/due" nil))
              (lumenna--acting
               (run-hook-with-args 'lumenna-changed-functions lumenna--acting nil)
               (setq lumenna--acting nil)))
        (funcall lumenna-announce-function (car said) (cdr said))))
    (run-hook-with-args 'lumenna-turned-functions turn)))

(defun lumenna--when-minibuffer-free (ask &rest args)
  "Call ASK, which asks in the minibuffer, with ARGS, once no other prompt is open.
What the app asks by itself comes while the person may be answering something
else, where a second prompt is an error and the question would be lost."
  (if (zerop (minibuffer-depth))
      (apply ask args)
    (letrec ((again (lambda ()
                      (remove-hook 'minibuffer-exit-hook again)
                      (apply #'run-at-time 0 nil #'lumenna--when-minibuffer-free ask args))))
      (add-hook 'minibuffer-exit-hook again))))

(defun lumenna--open-outside (opening)
  "Open OPENING, a meeting or a block's place, as `browse-url' opens anything.
Say so where Emacs has nothing for any of its addresses."
  (unless (seq-some (lambda (address) (condition-case nil (progn (browse-url address) t) (error nil)))
                    (plist-get opening :addresses))
    (funcall lumenna-announce-function (plist-get opening :unopened) nil)))

(defun lumenna--save-file (file)
  "Save FILE, a backup or an export the app made, where the person says."
  (condition-case nil
      (let ((name (expand-file-name (read-file-name (lumenna--prompt (lumenna-word :save_as)) nil nil nil (plist-get file :name)))))
        (if (and (file-exists-p name)
                 (not (yes-or-no-p (lumenna--prompt (format (lumenna-word :already_there) (abbreviate-file-name name))))))
            (message "%s" (lumenna-word :not_saved))
          (let ((coding-system-for-write 'binary))
            (write-region (base64-decode-string (plist-get file :data)) nil name))
          (message "%s" (format (lumenna-word :saved) (abbreviate-file-name name)))))
    (quit (message "%s" (lumenna-word :not_saved)))))

(defvar lumenna--ticking nil
  "The timer that takes in another process's writes and the minute.")

(defun lumenna--tick ()
  "Have the app take in what changed elsewhere, or a new minute."
  (when (and lumenna--connection (jsonrpc-running-p lumenna--connection))
    (jsonrpc-notify lumenna--connection 'app.tick (make-hash-table))
    ;; A function added, or the last taken away, since.
    (lumenna--follow-happenings)
    (dolist (buffer (buffer-list))
      (with-current-buffer buffer
        (when (and lumenna--source (derived-mode-p 'lumenna-list-mode))
          (ignore-errors (lumenna-refresh)))))))

(defun lumenna--start-ticking ()
  "Tick every half minute, for now to move."
  (lumenna--stop-ticking)
  (setq lumenna--ticking (run-at-time 30 30 #'lumenna--tick)))

(defun lumenna--stop-ticking ()
  "Stop ticking."
  (when lumenna--ticking
    (cancel-timer lumenna--ticking)
    (setq lumenna--ticking nil)))

(defun lumenna--show-screen (name mode events &optional screen)
  "Show buffer NAME in MODE, drawing a screen sent EVENTS; return the buffer.
SCREEN is the screen to draw, else a new one, or the buffer's own if NAME
already draws one.  EVENTS are sent there first."
  (lumenna--connection)
  (lumenna--follow-clock)
  (let ((buffer (get-buffer-create name)))
    (with-current-buffer buffer
      (unless (derived-mode-p mode) (funcall mode))
      (unless lumenna--screen
        (lumenna--attach (or screen (prog1 lumenna--next-screen (cl-incf lumenna--next-screen))))
        (setq lumenna--opened-with events))
      (dolist (event events) (lumenna-send event))
      (lumenna--settle)
      (unless lumenna--view
        ;; A screen the app had already drawn as it was: no turn comes for it.
        (let ((shown (jsonrpc-request (lumenna--connection) 'app.view (list :screen lumenna--screen))))
          (setq lumenna--view (plist-get shown :view) lumenna--lines (plist-get shown :lines))
          (lumenna--redraw))))
    (pop-to-buffer-same-window buffer)
    (set-buffer buffer)
    (lumenna--follow t)
    (set-buffer buffer)
    buffer))

(defun lumenna--home-buffer ()
  "Home's buffer, screen 0, made if it is not there yet, not shown."
  (lumenna--connection)
  (or (get-buffer (lumenna--buffer-name))
      (with-current-buffer (get-buffer-create (lumenna--buffer-name))
        (lumenna-home-mode)
        (lumenna--attach 0)
        ;; Sent again over a new connection, as a screen's opening events are.
        (setq lumenna--opened-with (list "Home"))
        (lumenna-send "Home")
        (lumenna--settle)
        (unless lumenna--view
          (let ((shown (jsonrpc-request (lumenna--connection) 'app.view (list :screen 0))))
            (setq lumenna--view (plist-get shown :view) lumenna--lines (plist-get shown :lines))
            (lumenna--redraw)))
        (current-buffer))))

(defmacro lumenna--on-a-screen (&rest body)
  "Run BODY in this buffer if it draws a screen, else in the places' buffer."
  (declare (indent 0))
  `(if lumenna--screen
       (progn ,@body)
     (with-current-buffer (lumenna--home-buffer) ,@body)))

;;;; Rows and the buffers that list them

(defun lumenna--row-face (row)
  "The face for ROW, from its states."
  (let ((states (append (plist-get row :state) nil)))
    (cond ((lumenna--true (plist-get row :checked)) 'lumenna-done)
          ((member "overdue" states) 'lumenna-overdue)
          ((member "archived" states) 'lumenna-quiet)
          ;; The row says its priority in words too; the face and its voice only add to that.
          ((plist-get row :priority) (intern (format "lumenna-priority-%d" (plist-get row :priority))))
          (t (plist-get row :face)))))

(defun lumenna--heading (&rest parts)
  "A heading from PARTS that are not empty, as sentences."
  (string-join (seq-remove (lambda (p) (or (null p) (string-empty-p p))) parts) ". "))

(defun lumenna--colour (swatch)
  "SWATCH's value for how light or dark this frame is."
  (plist-get swatch (if (eq (frame-parameter nil 'background-mode) 'dark) :dark :light)))

(defun lumenna--swatch (swatch)
  "SWATCH, a colour of the core's palette, as a mark before a name.
Two spaces in its colour, then one: blank to speech and braille, which say
the colour's name in the line.  Nothing where the display has no colour."
  (if (and swatch (display-color-p))
      (concat (propertize "  " 'face (list :background (lumenna--colour swatch)))
              " ")
    ""))

(defun lumenna--insert-row (row)
  "Insert ROW as one line, indented by its depth, carrying the row."
  (let* ((depth (or (plist-get row :depth) 0))
         (start (point)))
    (insert (make-string (* 2 depth) ?\s)
            (lumenna--swatch (or (plist-get row :swatch) (plist-get (plist-get row :block) :swatch))))
    (let ((text (point)))
      (insert (or (plist-get row :text) (plist-get row :title)))
      (let ((face (lumenna--row-face row)))
        (when face (put-text-property text (point) 'face face))))
    (add-text-properties start (point) (list 'lumenna-row row 'lumenna-level (+ depth 2)))
    (run-hook-with-args 'lumenna-row-inserted-functions start (point) row)
    (insert "\n")))

(defun lumenna-row ()
  "The row at point, or a `user-error'."
  (or (get-text-property (line-beginning-position) 'lumenna-row)
      (lumenna--refusal :no_item)))

(defun lumenna--row-here ()
  "The row on this line, or nil."
  (get-text-property (line-beginning-position) 'lumenna-row))

(defun lumenna--row-key (row)
  "What tells ROW apart from the rest of its list."
  (or (plist-get row :key) (plist-get row :id)))

(defun lumenna--find (key)
  "The start of the line whose row is KEY, if there is one."
  (when key
    (save-excursion
      (goto-char (point-min))
      (let (found)
        (while (and (not found) (not (eobp)))
          (let ((row (get-text-property (point) 'lumenna-row)))
            (when (and row (equal (lumenna--row-key row) key)) (setq found (point))))
          (forward-line 1))
        found))))

(defun lumenna--insert-listing (listing)
  "Draw LISTING, (HEADING . ROWS), from the top of this buffer.
The heading is a line, or a row of its own: the day's, which carries the
day's actions."
  (let ((start (point))
        (heading (car listing)))
    (insert (if (stringp heading) heading (plist-get heading :text)))
    (add-text-properties start (point) '(face lumenna-heading lumenna-level 1))
    (unless (stringp heading)
      (put-text-property start (point) 'lumenna-row heading))
    (insert "\n"))
  (mapc #'lumenna--insert-row (cdr listing))
  (when (and (null (cdr listing)) lumenna--empty (not (string-empty-p lumenna--empty)))
    ;; No row: only what the list says, at the level under the heading.
    (let ((start (point)))
      (insert lumenna--empty)
      (add-text-properties start (point) '(face lumenna-quiet lumenna-level 2))
      (insert "\n"))))

(defun lumenna--held-view ()
  "This buffer's list's row in hand and landing count, as the view has them."
  (if lumenna--held (plist-get lumenna--view lumenna--held) lumenna--view))

(defun lumenna--landing ()
  "How many times the app has moved point here: a count to compare.
Its landings, and for the screen's own list each time a command went to a
place or a day (`went'), the one shown already among them."
  (let ((landing (plist-get (lumenna--held-view) :landing)))
    (and (numberp landing)
         (if lumenna--held landing (+ landing (or (plist-get lumenna--view :went) 0))))))

(defun lumenna--place-of (position)
  "Where POSITION is, for `lumenna--find-place' in the list drawn again.
Its row's key (none on the heading, whose words are no row), how many lines
into the row it is, how many characters into the line, and the line's number."
  (save-excursion
    (goto-char position)
    (let ((line (line-number-at-pos)) (across (- position (line-beginning-position))) (down 0) row)
      (beginning-of-line)
      (setq row (lumenna--row-here))
      ;; A row of several lines, a task's notes, carries itself between them.
      (while (and row (not (bobp)) (eq row (get-text-property (1- (point)) 'lumenna-row)))
        (forward-line -1)
        (cl-incf down))
      (list (lumenna--row-key row) down across line))))

(defun lumenna--find-place (place)
  "The position now of PLACE, from `lumenna--place-of'.
On the same row, as far into it as there still is; its row gone, the start of
the line that took its place."
  (pcase-let ((`(,key ,down ,across ,line) place))
    (save-excursion
      (let ((found (lumenna--find key)))
        (goto-char (or found (point-min)))
        (if found
            (let ((row (lumenna--row-here)))
              (dotimes (_ down)
                (when (eq row (get-text-property (line-end-position) 'lumenna-row)) (forward-line 1))))
          (forward-line (1- (min line (count-lines (point-min) (point-max))))))
        (if (or found (null key))
            (min (+ (point) across) (line-end-position))
          (point))))))

(defun lumenna--draw-listing (listing &optional focus)
  "Draw LISTING in place of what this buffer shows, moving nobody.
Point in the buffer and in each window showing it stays where it was in its
row, or on the heading.  FOCUS is the row the app moved to, for the window the
person is in, or the one showing the buffer; the first time, with no FOCUS
there, the first row is."
  (let* ((inhibit-read-only t)
         (first (= (buffer-size) 0))
         (acting (get-buffer-window (current-buffer) t))
         (places (mapcar (lambda (window) (cons window (lumenna--place-of (window-point window))))
                         (get-buffer-window-list (current-buffer) nil t)))
         (here (or (cdr (assq acting places)) (lumenna--place-of (point)))))
    (erase-buffer)
    (lumenna--insert-listing listing)
    (let ((at (or (lumenna--find focus)
                  (if (and first (cdr listing))
                      (save-excursion (goto-char (point-min)) (forward-line 1) (point))
                    (lumenna--find-place here)))))
      (pcase-dolist (`(,window . ,place) places)
        (set-window-point window (if (or first (eq window acting)) at (lumenna--find-place place))))
      (goto-char at))))

(defun lumenna--redraw ()
  "Draw this buffer from its view.
Point stays where it was, and goes to the row in hand only when the app moved
it there (its landing went up): never because a sync or a minute redrew the
list."
  (when (and lumenna--draw lumenna--view (not lumenna--reopening))
    (let* ((held (lumenna--held-view))
           (landing (lumenna--landing))
           (land (and (numberp landing) (or (null lumenna--landed) (> landing lumenna--landed))))
           (listing (funcall lumenna--draw)))
      (setq lumenna--landed landing)
      (lumenna--draw-listing listing (and land (plist-get held :focus))))))

(defun lumenna-refresh ()
  "Read this buffer's list again, keeping point on the same item."
  (interactive)
  (cond (lumenna--screen
         (jsonrpc-notify (lumenna--connection) 'app.tick (make-hash-table))
         (lumenna--settle)
         (lumenna--redraw))
        (lumenna--source (lumenna--draw-listing (funcall lumenna--source)))))

(defvar-local lumenna--activate nil
  "What RET does: a function of the row at point.")

(defun lumenna-activate ()
  "Do the main thing for the item at point."
  (interactive)
  (if lumenna--activate
      (funcall lumenna--activate (lumenna-row))
    (lumenna--refusal :nothing_to_do)))

;;;; The app's questions, asked in the minibuffer

(defun lumenna--prompt (&rest parts)
  "PARTS that are not empty, as one minibuffer prompt, ending as Emacs's do.
A part ending in a full stop is followed by the next directly; the prompt
ends \": \", or \"? \" when its last part is a question."
  (let ((text (string-join
               (mapcar (lambda (p) (string-remove-suffix "." (string-trim-right p)))
                       (seq-remove (lambda (p) (or (null p) (string-blank-p p))) parts))
               ". ")))
    (if (string-suffix-p "?" text) (concat text " ") (concat (string-remove-suffix ":" text) ": "))))

(defun lumenna--with-default (prompt default)
  "PROMPT, which ends \": \", saying DEFAULT as Emacs's prompts do: \"(default 2)\"."
  ;; `format-prompt' reads its prompt as a format; the core's words are text.
  (format-prompt (string-replace "%" "%%" (string-remove-suffix ": " prompt)) default))

(defun lumenna--question-title (question)
  "QUESTION's title as a prompt starts with it: in sentence case, as prompts are.
A menu's item is Title Case; what the minibuffer asks is a sentence."
  (or (plist-get question :sentence) (plist-get question :title)))

(defun lumenna--unique (lines)
  "LINES, an alist keyed by text, with each repeated key told apart by a number.
Never one that another line is already called."
  (let ((taken (mapcar #'car lines))
        (seen (make-hash-table :test #'equal)))
    (mapcar (lambda (line)
              (let ((key (car line))
                    (count 1))
                (when (gethash key seen)
                  (while (progn (setq count (1+ count)
                                      key (format "%s (%d)" (car line) count))
                                (or (gethash key seen) (member key taken)))))
                (puthash key t seen)
                (cons key (cdr line))))
            lines)))

(defvar lumenna--forms nil
  "How each form the app leaves to a client opens.
An alist from (SUBJECT . KIND), as an action names them, to a function of
the action.")

(defun lumenna-define-form (subject kind function)
  "Open FUNCTION's form for an action of SUBJECT and KIND that asks for one.
FUNCTION is called with the action, from the buffer it was asked on."
  (setf (alist-get (cons subject kind) lumenna--forms nil nil #'equal) function))

(defvar lumenna--typed nil
  "What was last typed for a text question, kept for the question asked again.")

(defun lumenna--ask-text (asking)
  "Read the line ASKING's text question asks for; sent as typed, even empty.
Asked again after its refusal, the core's reason, with what was typed.  A
line in the filter language (`:syntax') completes as the list's filter does."
  (let* ((action (plist-get asking :action))
         (question (plist-get asking :question))
         (refusal (plist-get asking :refusal))
         (syntax (plist-get asking :syntax))
         (prompt (lumenna--prompt refusal (lumenna--question-title question) (plist-get question :hint)
                                  (plist-get question :label)))
         (initial (if refusal lumenna--typed (plist-get question :initial))))
    (if (eq (plist-get asking :secret) t)
        ;; Hidden, and kept neither for asking again nor in the minibuffer's history.
        (read-passwd prompt)
      (setq lumenna--typed
            (cond (syntax
                   (lumenna-read-line prompt syntax initial
                                      (if (equal syntax "filter") 'lumenna-filter-history 'lumenna-add-history)))
                  ;; Not the action's own question: how long a pick is meant to take.
                  ((not (equal question (plist-get action :question)))
                   (read-from-minibuffer prompt initial))
                  (t (read-string prompt initial)))))))

(defun lumenna--ask-pick (asking)
  "Pick one of what ASKING offers: Put in a Block's ends in Another Day, the app's."
  (let* ((question (plist-get asking :question))
         (choices (append (plist-get (plist-get asking :choices) :choices) nil))
         (lines (append (plist-get lumenna--lines :choices) nil))
         (named (lumenna--unique (cl-mapcar (lambda (choice line) (cons (plist-get line :text) choice))
                                            choices lines)))
         ;; Why a choice is offered ("Suggested because ...") is its description:
         ;; beside it as completion shows it, never in the name typed.
         (completion-extra-properties
          (list :annotation-function
                (lambda (line)
                  (let* ((choice (cdr (assoc line named)))
                         (reason (plist-get choice :reason)))
                    (concat "  " (lumenna--swatch (plist-get choice :swatch))
                            (if (and reason (not (string-empty-p reason))) reason ""))))))
         (picked (cdr (assoc (completing-read (lumenna--prompt (plist-get asking :refusal) (plist-get question :title))
                                              named nil t)
                             named))))
    (when picked (list :answer "picked" :id (plist-get picked :id)))))

(defun lumenna--ask-choose (question)
  "One of QUESTION's answers, by its title."
  (let* ((answers (mapcar (lambda (a) (cons (plist-get a :title) (plist-get a :id)))
                          (append (plist-get question :answers) nil)))
         (title (completing-read (lumenna--prompt (plist-get question :message) (plist-get question :title))
                                 answers nil t)))
    (list :answer "picked" :id (cdr (assoc title answers)))))

(defun lumenna--ask (asking)
  "Ask ASKING, the question the app has open, and give its answer.
Nil to leave it unanswered; `:again' when it was answered another way (a
form opened, another day's blocks asked for)."
  (let* ((question (plist-get asking :question))
         (action (plist-get asking :action))
         (refusal (plist-get asking :refusal)))
    (pcase (plist-get question :ask)
      ("immediate" (list :answer "yes"))
      ("confirm"
       ;; What going ahead does, then the question, which the answer follows.
       (and (yes-or-no-p (lumenna--prompt refusal (plist-get question :message) (plist-get question :title)))
            (list :answer "yes")))
      ("text" (when-let* ((text (lumenna--ask-text asking)))
                (list :answer "text" :text text)))
      ("pick" (lumenna--ask-pick asking))
      ("choose" (lumenna--ask-choose question))
      ("form"
       (let ((open (alist-get (cons (plist-get action :subject) (plist-get action :kind)) lumenna--forms nil nil #'equal)))
         (unless open (lumenna--refusal :no_form_here (plist-get action :title)))
         ;; The form is this client's: the app's question is let go, and the form opens.
         (lumenna-send "Cancel")
         (lumenna--settle)
         (funcall open action)
         :again))
      (_ (lumenna--refusal :cannot_ask_here (or (plist-get action :title) ""))))))

(defvar lumenna--block-form-function nil
  "What fills in the app's block form while it is open: `lumenna-day''s.")

(defun lumenna--follow (&optional quietly)
  "Wait until the app is still, then answer what it opened on this screen.
Each question it asks is asked in the minibuffer, one after another -- a
refusal asks again with why -- and the block form is filled in; what it
opened as a screen of its own then opens in a buffer.  QUIETLY leaves an
action's sentence unsaid when nothing came of it."
  (let ((buffer (current-buffer)))
    (lumenna--settle)
    (catch 'done
      (dotimes (_ 50)
        (with-current-buffer buffer
          (let ((asking (plist-get lumenna--view :asking)))
            (cond
             (asking
              ;; A key whose action is the core's to choose learns it here, for its sound.
              (unless lumenna--acting
                (when-let* ((action (plist-get asking :action)))
                  (setq lumenna--acting (format "%s/%s" (plist-get action :subject) (plist-get action :kind)))))
              (let ((answer (condition-case nil
                                (lumenna--ask asking)
                              (quit (lumenna-send "Cancel") (lumenna--settle)
                                    (setq lumenna--acting nil)
                                    (signal 'quit nil)))))
                (cond ((eq answer :again) (lumenna--settle))
                      (answer (let ((refusals (plist-get lumenna--view :refusals)))
                                (lumenna-send (list :Answer answer)) (lumenna--settle)
                                ;; Answered and nothing moved, not even a refusal, the same one
                                ;; again counted: asking again would loop.
                                (when (and (equal asking (plist-get lumenna--view :asking))
                                           (equal refusals (plist-get lumenna--view :refusals)))
                                  (throw 'done nil))))
                      (t (lumenna-send "Cancel") (lumenna--settle)
                         (setq lumenna--acting nil)
                         (unless quietly (message "%s" (lumenna-word :nothing_done)))
                         (throw 'done nil)))))
             ((and (plist-get lumenna--view :block_form) lumenna--block-form-function)
              (funcall lumenna--block-form-function)
              (lumenna--settle))
             (t (throw 'done nil)))))))
    ;; What a hook opens is left current, as the window it shows in makes it.
    (when (buffer-live-p buffer)
      (set-buffer buffer)
      (run-hooks 'lumenna-followed-hook))))

;;;; Actions: what can be done to a row, as the app offers it

;; Which actions a row has, what each is called and what it asks are the
;; app's: every row carries its `:actions', in short.  A key runs "the action of this
;; kind on the row at point", so it does nothing the row does not offer, and
;; `.' offers them all by name.

(defvar-local lumenna--actions-function nil
  "A function of no arguments giving the actions here, or nil for the row's own.
One task's buffer offers the task's, whatever field point is on.")

(defun lumenna-actions ()
  "The actions offered on what point is on, in the app's order."
  (append (if lumenna--actions-function
              (funcall lumenna--actions-function)
            (plist-get (lumenna--row-here) :actions))
          nil))

(defun lumenna--side ()
  "The side list this buffer lists, as the app names it."
  (pcase lumenna--held
    (:sidebar_held "Sidebar") (:reminders_held "Reminders") (:devices_held "Devices") (:due_held "Due")))

(defun lumenna--hold (row)
  "Put ROW in hand, the app's way: this list's row, or a side list's."
  (when-let* ((key (and row (lumenna--row-key row))))
    (lumenna-send (if lumenna--held (list :Hold (vector (lumenna--side) key)) (list :Focus key)))))

(defvar lumenna--acted-on nil
  "The row the last action was done to: what a buffer it opens is named after.")

(defun lumenna--acting-on (row)
  "Which row an action offered on ROW is for, as the app names it.
A task's buffer offers its task's; a side list's row is named there; a row
standing for something else names it as its `:on' (Settings' own buttons)."
  (cond (lumenna--actions-function "Details")
        ((null row) (lumenna--refusal :nothing_to_do))
        ((plist-get row :on))
        (lumenna--held (list :Held (vector (lumenna--side) (lumenna--row-key row))))
        (t (list :Row (lumenna--row-key row)))))

(defun lumenna-act (action &optional row on)
  "Do ACTION, offered in short on ROW (or on what ON names), the app's way.
The app puts the row in hand and runs its action whole as it has it now; what
it asks is asked."
  (setq lumenna--acted-on row)
  (setq lumenna--acting (format "%s/%s" (plist-get action :subject) (plist-get action :kind)))
  (lumenna-send (list :ActOn (vector (or on (lumenna--acting-on row)) action)))
  (lumenna--follow))

(defun lumenna--choose-action (prompt actions)
  "One of ACTIONS, chosen by its title, asking PROMPT."
  (let ((titles (mapcar (lambda (a) (cons (plist-get a :title) a)) actions)))
    (cdr (assoc (completing-read prompt titles nil t) titles))))

(defun lumenna-act-kind (kinds &optional at)
  "Do the action of one of KINDS that the row at AT, or at point, offers.
Where it offers several (one Stop Waiting per task waited for), choose one;
where it offers none, the app runs what the row's own task offers, or says why
not."
  (let* ((here (lambda (of) (save-excursion (goto-char (or at (point))) (funcall of))))
         (actions (funcall here #'lumenna-actions))
         (row (funcall here #'lumenna--row-here))
         (matching (seq-filter (lambda (a) (member (plist-get a :kind) kinds)) actions)))
    (cond ((cdr matching) (lumenna-act (lumenna--choose-action (lumenna--prompt (lumenna-words :which)) matching) row))
          (matching (lumenna-act (car matching) row))
          ((null actions) (lumenna--refusal :nothing_to_do))
          (t (lumenna--run-kinds row kinds)))))

(defun lumenna--run-kinds (row kinds)
  "Have the app run KINDS on ROW, whose own actions hold none of them.
A sitting's go to its task, and what nothing there offers is refused in the
app's words.  A task's buffer runs them on the details' task, which no row
holds."
  (unless lumenna--actions-function (lumenna--hold row))
  (setq lumenna--acted-on row lumenna--acting nil)
  (let ((lumenna--refused (list 'refused)))
    (lumenna-send (if lumenna--actions-function
                      (list :Details (list :Run (vconcat kinds)))
                    (list :Run (vconcat kinds))))
    (lumenna--settle)
    (when (cdr lumenna--refused)
      (user-error "%s" (string-join (cdr lumenna--refused) " "))))
  (lumenna--follow))

(defun lumenna-act-at-point ()
  "Choose one of the actions offered on this line, by name, and do it."
  (interactive)
  (let ((actions (lumenna-actions)))
    (unless actions (lumenna--refusal :nothing_to_do))
    (lumenna-act (lumenna--choose-action (lumenna--prompt (lumenna-words :details :actions)) actions) (lumenna--row-here))))

(defmacro lumenna-define-action (name kinds doc)
  "Define NAME, a command doing the row's action of one of KINDS.
DOC is its documentation."
  (declare (indent 2) (doc-string 3))
  `(defun ,name ()
     ,doc
     (interactive)
     (lumenna-act-kind ',kinds)))

(lumenna-define-action lumenna-act-done ("mark_done" "mark_not_done")
  "Mark the task at point done, or not done if it is.")
(lumenna-define-action lumenna-act-edit ("edit" "edit_task")
  "Edit what is at point: a task's details, a block's fields, a reminder's time.")
(defun lumenna-press (key)
  "Press KEY, a command of the shared table (\"delete\"), on the row at point.
What it runs there is the core's, the same on every app; a row it runs
nothing on says why in the app's words.  A task's buffer presses it on the
details' task, which no row holds."
  (let ((row (lumenna--row-here)))
    ;; One of the screen's own actions, as Home lists them, is no row of the app's: a key
    ;; pressed there would run on whatever row the app last held.
    (unless (or lumenna--actions-function (and row (not (plist-get row :screen_action))))
      (lumenna--refusal :nothing_to_do))
    (setq lumenna--acted-on row lumenna--acting nil)
    (if lumenna--actions-function
        (lumenna-send (list :KeyOn (vector "Details" key)))
      ;; Named with its row, a key never runs on the row that took the place of one gone.
      (lumenna-send (list :KeyOn (vector (lumenna--acting-on row) key))))
    (lumenna--follow)))

(defmacro lumenna-define-command (name id doc)
  "Define NAME, a command pressing ID of the shared table on the row at point.
What ID runs is the core's (`keys::what_runs').  DOC is its documentation."
  (declare (indent 2) (doc-string 3))
  `(defun ,name ()
     ,doc
     (interactive)
     (lumenna-press ,id)))

(defun lumenna-act-delete ()
  "Delete what is at point, as the core says the delete key does.
To the trash, from the trash, out of a block, or a device unpaired; never
erased permanently, which is only ever chosen by name."
  (interactive)
  (lumenna-press "delete"))
(lumenna-define-action lumenna-act-restore ("restore" "restore_day")
  "Bring back what is at point: a task from the trash, a day of a block.")
(lumenna-define-action lumenna-act-rename ("rename")
  "Rename what is at point.")
(lumenna-define-action lumenna-act-move-up ("move_up")
  "Move what is at point one place up among its siblings.")
(lumenna-define-action lumenna-act-move-down ("move_down")
  "Move what is at point one place down among its siblings.")
(lumenna-define-action lumenna-act-move-to-top ("move_to_top_level")
  "Take what is at point out from under its parent.")
(lumenna-define-action lumenna-act-reminders ("reminders")
  "List the reminders of the task or block at point, to add or remove one.")
(lumenna-define-action lumenna-toggle ("collapse" "expand")
  "Fold or unfold what sits under the item at point.")

(defun lumenna-undo ()
  "Undo the last change this device made to the store, wherever it was made."
  (interactive)
  (lumenna--on-a-screen
    (lumenna-send "Undo")
    (lumenna--follow)))

(defun lumenna-redo ()
  "Redo the change most recently undone."
  (interactive)
  (lumenna--on-a-screen
    (lumenna-send "Redo")
    (lumenna--follow)))

;;;###autoload
(defun lumenna-print ()
  "Print a day, a week, a month, a quarter or a year.
What is made is a page to keep, for a browser to print, or a braille file, to
emboss; which, and of what, is asked."
  (interactive)
  (lumenna--on-a-screen
    (setq lumenna--acting nil)
    (lumenna-send (list :Key "print"))
    (lumenna--follow)))

;;;###autoload
(defun lumenna-time-left ()
  "Say the timer as it is: what it runs on, how long so far, and what is left.
The app's Time Left, from anywhere; with no timer running, what a start
would start."
  (interactive)
  (lumenna--on-a-screen
    (setq lumenna--acting nil)
    (lumenna-send (list :Key "time-left"))
    (lumenna--follow)))

;;;###autoload
(defun lumenna-new-from-template ()
  "Make what a template holds, from the day asked for.
Offers the templates that make what this screen lists; the last choice renames
or deletes one.  `lumenna-act-save-as-template' saves one."
  (interactive)
  (lumenna--on-a-screen
    (setq lumenna--acting nil)
    (lumenna-send (list :Key "new-from-template"))
    (lumenna--follow)))

;;;; A screen's own actions

;; What a screen offers of its own beside its rows -- New Task, the filter, the
;; day's moves, Undo -- is the app's (`screen_actions'), in its order and
;; words.  Each runs as the shared table's key (`Key'), but where a screen of
;; the app's is a buffer of its own here, or the line is the minibuffer's, or it
;; is the shell's own to run (`shell'): then this client's command runs it.

(declare-function lumenna-tasks-filter "lumenna-tasks" (query))
(declare-function lumenna-settings "lumenna-settings" ())
(declare-function lumenna-sync-now "lumenna-settings" ())
(declare-function lumenna-reminders-due "lumenna-reminders" ())
(declare-function lumenna-what-now "lumenna-day" ())
(declare-function lumenna-energy-today "lumenna-day" ())

(defvar lumenna-screen-action-commands
  '(;; The line is read in the minibuffer: after the same `Typing' the key opens.
    ("new-task" . lumenna-add)
    ;; Settings, the devices and today are buffers of their own, each its own screen: the key
    ;; would open them over this one.
    ("settings" . lumenna-settings)
    ("sync-now" . lumenna-sync-now)
    ("what-now" . lumenna-what-now)
    ("energy-today" . lumenna-energy-today)
    ;; The shell's own (`shell').
    ("filter" . lumenna-tasks-filter)
    ("keyboard-help" . lumenna-help)
    ("about" . lumenna-about)
    ("reminders-due" . lumenna-reminders-due))
  "This client's command for each of a screen's own actions it runs itself, by id.
Every other one is sent to the app as its key.")

(defun lumenna--screen-actions ()
  "This buffer's screen's own actions, in the app's order."
  (append (plist-get lumenna--view :screen_actions) nil))

(defun lumenna-run-screen-action (action)
  "Do ACTION, one of the screen's own, as the app offers it."
  (let* ((id (plist-get action :id))
         (own (cdr (assoc id lumenna-screen-action-commands))))
    (cond (own (call-interactively own))
          ((lumenna--true (plist-get action :shell))
           (lumenna--refusal :cannot_ask_here (plist-get action :title)))
          (t (setq lumenna--acting nil)
             (lumenna-send (list :Key id))
             (lumenna--follow)))))

(defun lumenna-screen-action (&optional id)
  "Choose one of this screen's own actions by name, and do it.
New Task, New Block, the day's moves, Undo and the rest, as the app lists
them for the screen shown; with ID, that one."
  (interactive)
  (let* ((actions (lumenna--screen-actions))
         (action (if id
                     (seq-find (lambda (a) (equal (plist-get a :id) id)) actions)
                   (and actions
                        (lumenna--choose-action (lumenna--prompt (lumenna-words :screen_actions)) actions)))))
    (unless action (lumenna--refusal :nothing_to_do))
    (lumenna-run-screen-action action)))

(defun lumenna--screen-action-menu (_items)
  "The menu's items for this buffer's screen's own actions, as it is drawn.
One that asks something first ends \"...\", as Emacs's menus mark one."
  (mapcar (lambda (action)
            (vector (concat (plist-get action :title) (if (lumenna--true (plist-get action :asks)) "..." ""))
                    (list 'lumenna-screen-action (plist-get action :id))
                    :active (lumenna--true (plist-get action :enabled))))
          (lumenna--screen-actions)))

(defun lumenna-about ()
  "Say what Lumenna is: its name and version, what it does, where it lives.
Every line the core gives an About screen, its website and where to report a
problem among them."
  (interactive)
  (let ((lines (append (lumenna-words :about_lines) nil)))
    (funcall lumenna-announce-function (car lines) (cdr lines))))

;;;; Keys, menus and the list mode

(defun lumenna--outline-level ()
  "The outline level of the line at point: the item's depth, below the heading."
  (or (get-text-property (line-beginning-position) 'lumenna-level) 1))

(defvar lumenna-command-map (make-sparse-keymap)
  "Lumenna's commands, from anywhere.
Bind it to a prefix, as (keymap-global-set \"C-c l\" lumenna-command-map);
its ? lists the rest.")

(defmacro lumenna-define-keys (owner &rest groups)
  "Bind GROUPS in OWNER's keymap, and keep them for its help.
OWNER is a mode, whose map is OWNER-map, or a keymap variable.  Each group
is (HEADING (KEY DESCRIPTION COMMAND)...), HEADING and DESCRIPTION naming
the core's words as `lumenna-word' takes them.  The same definition does
both, so the help cannot name a key the buffer lacks."
  (declare (indent 1))
  `(lumenna--define-keys ',owner ',groups))

(defun lumenna--define-keys (owner groups)
  "Bind GROUPS in OWNER's keymap, keep them for its help, and mark the mode.
A Lumenna command bound only in modes is marked as theirs, as
\(interactive nil MODE) would, so \[execute-extended-command] can leave it out
elsewhere; one the global map also binds works anywhere."
  (let* ((mode (and (boundp (derived-mode-map-name owner)) owner))
         (map (symbol-value (if mode (derived-mode-map-name owner) owner))))
    (dolist (group groups)
      (dolist (binding (cdr group))
        (let ((command (nth 2 binding)))
          (keymap-set map (car binding) command)
          (cond ((not mode) (function-put command 'command-modes nil))
                ((and (string-prefix-p "lumenna-" (symbol-name command))
                      (not (where-is-internal command lumenna-command-map t)))
                 (function-put command 'command-modes
                               (cl-adjoin mode (function-get command 'command-modes)))))))))
  (put owner 'lumenna-keys groups)
  (lumenna--define-menu owner))

(defun lumenna--key-groups (owner)
  "OWNER's key groups, then those of the modes it derives from.
A key is listed once, under the nearest mode that binds it, as it acts."
  (let (seen groups)
    (while owner
      (dolist (group (get owner 'lumenna-keys))
        (let ((bindings (seq-remove (lambda (binding) (member (car binding) seen)) (cdr group))))
          (setq seen (append (mapcar #'car bindings) seen))
          (when bindings (push (cons (car group) bindings) groups))))
      (setq owner (get owner 'derived-mode-parent)))
    (nreverse groups)))

(defun lumenna--label (spec fallback)
  "SPEC's word, for a menu drawn now; FALLBACK while no word is known yet.
A menu is drawn without asking for them, which would connect from inside
redisplay: before Lumenna is first opened, its menu names each command by
its function."
  (if lumenna--words (lumenna-word spec) fallback))

(defun lumenna--menu-name ()
  "The name of Lumenna's menus.
Before Lumenna is first opened nothing has said its name, and the menu bar
needs one: then it is the package's."
  (if lumenna--words (lumenna--name) "Lumenna"))

(defun lumenna--menu (owner)
  "A menu of OWNER's keys, grouped as its help groups them.
Where two keys run one command, the menu lists it once; the menu shows
whichever key it is reached by.  Every name is the core's, read as the menu
is drawn (`:label').  A mode's menu ends in its screen's own actions, as the
app lists them while the menu is drawn."
  (append (list "Lumenna" :label '(lumenna--menu-name))
          (seq-map-indexed
           (lambda (group index)
             (let (seen)
               (append (list (format "%s" index) :label `(lumenna--label ',(car group) ,(format "%s" index)))
                       (delq nil (mapcar (lambda (binding)
                                           (let ((command (nth 2 binding)))
                                             (unless (memq command seen)
                                               (push command seen)
                                               (vector (symbol-name command) command
                                                       :label `(lumenna--label ',(nth 1 binding) ,(symbol-name command))))))
                                         (cdr group))))))
           (lumenna--key-groups owner))
          (when (boundp (derived-mode-map-name owner))
            (list (list "screen" :label '(lumenna--label '(word :screen_actions) "screen")
                        :filter #'lumenna--screen-action-menu)))))

(defun lumenna--define-menu (owner)
  "Give OWNER's keys a menu: a mode's in its own map, the global ones under Tools.
The same definition makes the keys, the help and the menu, so a person can
use whichever they prefer and find the same commands."
  (if (boundp (derived-mode-map-name owner))
      (easy-menu-define nil (symbol-value (derived-mode-map-name owner))
        "Lumenna's commands here." (lumenna--menu owner))
    (define-key-after (lookup-key global-map [menu-bar tools]) [lumenna]
      (list 'menu-item '(lumenna--menu-name) (easy-menu-create-menu "Lumenna" (cddr (cdr (lumenna--menu owner))))))))

(define-derived-mode lumenna-list-mode special-mode "Lumenna"
  "A Lumenna list: one item per line, said in words.
Subtasks sit under their task, a level deeper; TAB folds them, as the app does.

\\{lumenna-list-mode-map}"
  (lumenna--mode-name)
  (setq-local truncate-lines nil)
  (setq-local revert-buffer-function (lambda (&rest _) (lumenna-refresh)))
  ;; Every line is an outline heading, its level the item's depth, for
  ;; Emacsvox's and Emacspeak's outline support; the folding is the app's.
  (setq-local outline-regexp "[^\n]")
  (setq-local outline-level #'lumenna--outline-level)
  (setq-local imenu-create-index-function #'lumenna--imenu-index))

(lumenna-define-keys lumenna-list-mode
  (:every_list
   ("n" :next_line next-line)
   ("p" :previous_line previous-line)
   ("RET" :main_thing lumenna-activate)
   ("." :line_actions lumenna-act-at-point)
   ("," (word :screen_actions) lumenna-screen-action)
   ("TAB" (kinds "collapse" "expand") lumenna-toggle)
   ("g" :read_again lumenna-refresh)
   ("u" (command "undo") lumenna-undo)
   ("y" (command "redo") lumenna-redo)
   ("?" :these_keys lumenna-help)
   ("h" :these_keys lumenna-help)
   ("L" :all_places lumenna)
   ("q" :leave_list quit-window)))

;; Emacs's own undo has nothing to undo in a read-only list; what is meant
;; there is the store's.
(keymap-set lumenna-list-mode-map "<remap> <undo>" #'lumenna-undo)
(keymap-set lumenna-list-mode-map "<remap> <undo-redo>" #'lumenna-redo)

(defun lumenna--imenu-index ()
  "Every item in this list, by its line, for `imenu' to go to."
  (let (index)
    (save-excursion
      (goto-char (point-min))
      (while (not (eobp))
        (when (get-text-property (point) 'lumenna-row)
          (push (cons (string-trim (buffer-substring-no-properties (point) (line-end-position)))
                      (point))
                index))
        (forward-line 1)))
    (nreverse index)))

(defun lumenna--show-list (name mode source &rest settings)
  "Show buffer NAME in MODE, listing SOURCE, a list that is not the app's.
SETTINGS are buffer-local pairs."
  (let ((buffer (get-buffer-create name)))
    (with-current-buffer buffer
      (unless (derived-mode-p mode) (funcall mode))
      (setq lumenna--source source)
      (while settings
        (set (make-local-variable (car settings)) (cadr settings))
        (setq settings (cddr settings)))
      (lumenna-refresh))
    (pop-to-buffer-same-window buffer)
    buffer))

;;;; Typing: completion and quick add

(defun lumenna--byte-offset (text chars)
  "CHARS characters into TEXT, as the UTF-8 byte offset the core counts in."
  (string-bytes (substring text 0 (min chars (length text)))))

(defun lumenna--char-offset (text bytes)
  "BYTES into TEXT's UTF-8, as a character offset, never inside a character."
  (let ((encoded (encode-coding-string text 'utf-8)))
    (length (decode-coding-string (substring encoded 0 (min bytes (length encoded))) 'utf-8))))

(defun lumenna--completion (syntax)
  "A `completion-at-point' function asking the core what could go at point.
SYNTAX is the language of the line, \"quick-add\", \"filter\" or \"field\"."
  (lambda ()
    (let* ((start (minibuffer-prompt-end))
           (text (minibuffer-contents-no-properties))
           (cursor (- (point) start))
           (found (ignore-errors
                    (jsonrpc-request (lumenna--connection) 'app.complete
                                     (list :text text :syntax syntax :cursor (lumenna--byte-offset text cursor)))))
           (candidates (and found (append (plist-get found :candidates) nil))))
      (when candidates
        (let ((labels (mapcar (lambda (c) (cons (plist-get c :text) (plist-get c :label))) candidates)))
          (list (+ start (lumenna--char-offset text (plist-get found :start)))
                (+ start (lumenna--char-offset text (plist-get found :end)))
                (mapcar #'car labels)
                :exclusive 'no
                ;; "project Work", not "#Work": the sigil is punctuation a
                ;; speech system may skip.
                :annotation-function
                (lambda (candidate) (concat "  " (cdr (assoc candidate labels))))))))))

(defvar-keymap lumenna-minibuffer-map
  :doc "The minibuffer for a quick-add line or a filter.
TAB completes; C-c C-r says how the line is understood so far."
  :parent minibuffer-local-map
  "TAB" #'completion-at-point
  "C-c C-r" #'lumenna-read-back)

(defvar-local lumenna--syntax nil
  "The language the minibuffer is reading, \"quick-add\", \"filter\" or \"field\".")

(defvar lumenna--reading-for nil
  "The buffer whose screen the minibuffer's line is read for.")

(defun lumenna-read-back ()
  "Say how the line typed so far is understood, before it is entered.
What the other apps show under the field as it is typed: a task's date,
priority and labels, or a filter's meaning and how many tasks it matches.
A field of your own is kept as typed, so it is said so."
  (interactive nil minibuffer-mode)
  (let ((text (minibuffer-contents-no-properties))
        (syntax lumenna--syntax)
        (cursor (- (point) (minibuffer-prompt-end))))
    (funcall lumenna-announce-function
             (if (string-blank-p text)
                 (lumenna-word :nothing_typed)
               (pcase syntax
                 ("quick-add"
                  (with-current-buffer (or lumenna--reading-for (lumenna--home-buffer))
                    (lumenna-send (list :Typing (list :Text (list :text text :cursor (lumenna--byte-offset text cursor)))))
                    (lumenna--settle)
                    (plist-get (plist-get lumenna--view :line) :readback)))
                 ("filter" (lumenna--filter-readback text))
                 ;; A field of one's own is kept as it is typed.
                 (_ text)))
             nil)))

(defun lumenna--filter-readback (text)
  "How the filter TEXT reads back, and how many tasks it matches.
Asked on a screen of its own, closed again: a line only read back filters no
list a person is reading."
  (let ((screen (prog1 lumenna--next-screen (cl-incf lumenna--next-screen)))
        (connection (lumenna--connection)))
    (lumenna-send (list :Open "Tasks") screen)
    (lumenna-send (list :Filter text) screen)
    (lumenna--settle)
    (unwind-protect
        (plist-get (plist-get (jsonrpc-request connection 'app.view (list :screen screen)) :lines) :readback)
      (jsonrpc-notify connection 'app.close (list :screen screen)))))

(defvar lumenna-add-history nil "Quick-add lines typed before.")
(defvar lumenna-filter-history nil "Filters typed before.")

(defun lumenna-read-line (prompt syntax &optional initial history example)
  "Read a line in SYNTAX, \"quick-add\", \"filter\" or \"field\", asking PROMPT.
The core completes it and reads it back.  INITIAL starts the line; HISTORY
is the history variable; EXAMPLE is what \\<minibuffer-local-map>\\[next-history-element] brings in."
  (let ((lumenna--reading-for (and lumenna--screen (current-buffer))))
    (minibuffer-with-setup-hook
        (lambda ()
          (setq lumenna--syntax syntax)
          (add-hook 'completion-at-point-functions (lumenna--completion syntax) nil t))
      (read-from-minibuffer prompt initial lumenna-minibuffer-map nil history
                            (and example (not (string-empty-p example)) example)))))

;;;###autoload
(defun lumenna-add ()
  "Add a task, written the way you would say it.
Such as \"call the bank tomorrow at 3pm p1 #Home @calls 15m\".  TAB completes
a project or label, and \\<lumenna-minibuffer-map>\\[lumenna-read-back] says how the line is understood
so far.  The line is checked first: an unknown project is said and nothing
is added; an unknown label becomes a new label.  In a project's list the
line starts with the project, as the app has it."
  (interactive)
  (lumenna--on-a-screen
    (let* ((start (plist-get lumenna--view :quick_add))
           (_ (lumenna-send (list :Typing "Open")))
           (text (unwind-protect
                     (lumenna-read-line (lumenna--prompt (lumenna-word :add_a_task)) "quick-add"
                                        (and start (not (string-empty-p start)) start) 'lumenna-add-history)
                   (lumenna-send (list :Typing "Close")))))
      (when (string-blank-p text) (lumenna--refusal :nothing_to_add))
      (lumenna-send (list :QuickAdd text))
      (lumenna--follow)
      (when-let* ((refused (plist-get lumenna--view :add_refused)))
        (user-error "%s" refused)))))

;;;; Home, and the menu of everything

;; Home is the app's (`Home', the view's `home'): its places, as every app's
;; sidebar has them, then what can be done from anywhere, a line each.  It is
;; screen 0, `*Lumenna*', where M-x lumenna starts.  Its row in hand is the
;; sidebar's, and RET is the core's Enter there (`open'): a heading folds, a
;; place opens.  The app opens a place on the screen it was asked on, where
;; here every place is a buffer of its own: so the place it went to opens in
;; its buffer, and screen 0 is put back over every task, Home shown again.

(define-derived-mode lumenna-home-mode lumenna-list-mode "Lumenna"
  "Home: Lumenna's places, then what can be done from anywhere.
RET opens a place, folds a heading, or does the action on its line.
Under each heading are its projects, labels or saved filters, each with
its own actions; a heading's adds another.

\\{lumenna-home-mode-map}"
  (lumenna--mode-name)
  (setq-local lumenna--held :sidebar_held)
  (setq-local lumenna--draw #'lumenna--home-rows)
  (setq-local lumenna--activate #'lumenna--home-activate))

(defun lumenna--place-row (entry)
  "ENTRY, one of the app's places, as a row."
  (list :key (plist-get entry :key) :text (plist-get entry :text)
        :title (plist-get entry :title)
        :depth (or (plist-get entry :depth) 0) :place (plist-get entry :kind)
        :actions (plist-get entry :offered) :swatch (plist-get entry :swatch)
        :role (if (plist-get (plist-get entry :kind) :Group) "heading" "place")
        :state (and (lumenna--true (plist-get entry :archived)) ["archived"])))

(defun lumenna--place-entries (entries)
  "ENTRIES, the app's places, as rows, leaving out what it folded away (`:hidden')."
  (delq nil (mapcar (lambda (entry) (unless (lumenna--true (plist-get entry :hidden)) (lumenna--place-row entry)))
                    entries)))

(defun lumenna--place-rows ()
  "The app's places, its sidebar, as rows."
  (cons (lumenna--name) (lumenna--place-entries (plist-get lumenna--view :sidebar))))

(defun lumenna--screen-action-row (action)
  "ACTION, one of the screen's own, as a line: RET does it.
One that does nothing now is quiet; done, the app says why."
  (list :key (concat "screen action " (plist-get action :id)) :role "button"
        :title (plist-get action :title) :text (plist-get action :title) :screen_action action
        :face (unless (lumenna--true (plist-get action :enabled)) 'lumenna-quiet)))

(defun lumenna--home-rows ()
  "Home as rows: its places, then its own actions.
Until the app shows it, the places alone."
  (if-let* ((home (plist-get lumenna--view :home)))
      (cons (plist-get home :title)
            (append (lumenna--place-entries (mapcar (lambda (place) (plist-get place :entry)) (plist-get home :places)))
                    (mapcar #'lumenna--screen-action-row (plist-get home :actions))))
    (lumenna--place-rows)))

(declare-function lumenna-open-place "lumenna-tasks" (place))

(defun lumenna--home-again ()
  "Show Home on screen 0 again, over every task, saying nothing.
Over every task, as screen 0 opened, so a task added from anywhere starts
with no project of its own."
  (let ((lumenna--heard (list 'heard)))
    (lumenna-send (list :Open "Tasks") 0)
    (lumenna-send "Home" 0)
    (lumenna--settle)))

(defun lumenna--home-activate (row)
  "RET on ROW of Home or the places: its action, or the core's Enter."
  (if-let* ((action (plist-get row :screen_action)))
      (lumenna-run-screen-action action)
    (lumenna--home-open row)))

(defun lumenna--home-open (row)
  "The core's Enter on ROW, a place or a heading: a heading folds, a place opens.
The place the app went to on screen 0 opens in its own buffer, as every
place does here, and Home comes back on screen 0."
  (unless (plist-get lumenna--view :home) (lumenna--home-again))
  (setq lumenna--acted-on row lumenna--acting nil)
  (lumenna-send (list :KeyOn (vector (lumenna--acting-on row) "open")))
  (lumenna--settle)
  (unless (plist-get lumenna--view :home)
    (let ((place (plist-get lumenna--view :place)))
      (lumenna--home-again)
      (when place (lumenna-open-place place)))))

(defun lumenna--home-kept ()
  "Show Home again where the app went on from it on screen 0.
A project made or renamed from Home goes to where it now is, as on a device
whose Home is its only list; here that place is a buffer of its own."
  (when (and (eql lumenna--screen 0) lumenna--view
             (not (plist-get lumenna--view :home))
             (not (plist-get lumenna--view :asking))
             (not (plist-get lumenna--view :proposal))
             (not (plist-get lumenna--view :reminders)))
    (lumenna--home-again)))

;; Last, after whatever else the app opened is shown.
(add-hook 'lumenna-followed-hook #'lumenna--home-kept t)

(defun lumenna-heading-action (group)
  "The action the places' GROUP heading offers: \"Projects\", \"Labels\", \"Filters\"."
  (with-current-buffer (lumenna--home-buffer)
    (or (car (append (plist-get (lumenna--group-entry group) :offered) nil))
        (lumenna--refusal :nothing_to_do))))

(defun lumenna--group-entry (group)
  "The heading GROUP among the app's places on this screen."
  (seq-find (lambda (e) (equal (plist-get (plist-get e :kind) :Group) group))
            (append (plist-get lumenna--view :sidebar) nil)))

;;;###autoload
(defun lumenna ()
  "Open Lumenna's Home: its places, then what can be done from anywhere.
RET opens a place or does an action; ? shows every command."
  (interactive)
  (pop-to-buffer-same-window (lumenna--home-buffer)))

(lumenna-define-keys lumenna-home-mode
  (:place_at_point
   ("RET" :open_or_fold lumenna-activate)
   ("r" (kinds "rename") lumenna-act-rename)
   ("M-p" (kinds "move_up") lumenna-act-move-up)
   ("M-n" (kinds "move_down") lumenna-act-move-down)
   ("d" (kinds "delete") lumenna-act-delete)))

;;;; Keys, listed

;; ? lists a buffer's keys in an ordinary buffer rather than a pop-up menu: one
;; line per key, read the way every other line is, by any screen reader.  A
;; transient menu needs its screen reader to follow transient's own window, and
;; Emacsvox's support for it falls silent under Emacs 31's transient.

(define-derived-mode lumenna-help-mode lumenna-list-mode "Lumenna Keys"
  "The keys of a Lumenna buffer, one per line.  RET runs one there.

\{lumenna-help-mode-map}"
  (lumenna--mode-name '(word :keys)))

(defvar-local lumenna--help-origin nil
  "The buffer whose keys this lists, where RET runs them.")

(defun lumenna--show-help (owner title)
  "List OWNER's keys under TITLE, to be run in the current buffer."
  (let ((origin (current-buffer))
        (groups (lumenna--key-groups owner)))
    (lumenna--show-list
     (lumenna--buffer-name (lumenna-words :keys)) #'lumenna-help-mode
     (lambda ()
       (cons (format (lumenna-word :keys_in) title "RET" "q")
             (mapcan (lambda (group)
                       (let ((heading (lumenna-word (car group))))
                         (cons (list :role "heading" :key heading :title heading :face 'lumenna-heading)
                               (mapcar (lambda (binding)
                                         (list :role "key" :key (car binding) :depth 1
                                               :title (format "%s: %s" (car binding) (lumenna-word (nth 1 binding)))
                                               :command (nth 2 binding)))
                                       (cdr group)))))
                     groups)))
     'lumenna--help-origin origin
     'lumenna--activate #'lumenna--help-run)))

(defun lumenna--help-run (row)
  "Go back to the buffer the keys are for, and run ROW's command there."
  (let ((command (or (plist-get row :command) (lumenna--refusal :a_heading)))
        (origin lumenna--help-origin))
    (quit-window)
    (when (buffer-live-p origin) (pop-to-buffer-same-window origin))
    (call-interactively command)))

(defun lumenna-help ()
  "List every key this buffer has, with what it does.  RET on one runs it."
  (interactive)
  (if (derived-mode-p 'lumenna-list-mode)
      (lumenna--show-help major-mode (string-trim (buffer-name) "\\*" "\\*"))
    (lumenna-dispatch)))

(lumenna-define-keys lumenna-command-map
  ((word :places)
   ("t" (command "go-today") lumenna-today)
   ("U" (command "go-upcoming") lumenna-upcoming)
   ("W" (command "go-weeks") lumenna-weeks)
   ("A" (command "go-ahead") lumenna-ahead)
   ("k" (command "go-tasks") lumenna-tasks)
   ("p" :projects lumenna-projects)
   ("l" :labels lumenna-labels)
   ("f" (word :filters) lumenna-filters)
   ("c" (word :calendars) lumenna-calendars)
   ("b" (command "go-blocks") lumenna-blocks)
   ("h" (command "go-history") lumenna-history)
   ("v" (command "go-review") lumenna-review)
   ("g" (command "go-report") lumenna-report)
   ("x" (command "go-trash") lumenna-trash)
   ("L" :all_places lumenna))
  (:doing
   ("a" :add_task lumenna-add)
   ("N" (command "new-from-template") lumenna-new-from-template)
   ("/" :search lumenna-search)
   ("u" (command "undo") lumenna-undo)
   ("y" (command "redo") lumenna-redo)
   ("n" (command "sync-now") lumenna-sync-now)
   ("T" (command "time-left") lumenna-time-left)
   ("H" (command "print") lumenna-print)
   ("z" (command "energy-today") lumenna-energy-today)
   ("r" (word :reminders_due) lumenna-reminders-due))
  ((command "settings")
   ("d" (command "devices") lumenna-devices)
   ("s" (command "settings") lumenna-settings))
  ((group "help")
   ("?" :these_keys lumenna-dispatch)))

;;;###autoload
(defun lumenna-dispatch ()
  "List everything Lumenna does from anywhere; RET on one runs it."
  (interactive)
  (lumenna--show-help 'lumenna-command-map (lumenna-word :from_anywhere)))

(provide 'lumenna)

(require 'lumenna-tasks)
(require 'lumenna-day)
(require 'lumenna-drawing)
(require 'lumenna-proposal)
(require 'lumenna-organise)
(require 'lumenna-settings)
(require 'lumenna-reminders)
(require 'lumenna-voice)
(with-eval-after-load 'emacsvox-aural-submission
  (require 'lumenna-emacsvox))

;;; lumenna.el ends here
