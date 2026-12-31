;;; lumenna-drawing.el --- A day or a week drawn beside its list -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Elijah Massey
;; SPDX-License-Identifier: MPL-2.0

;;; Commentary:

;; What the other apps draw beside a day, a week, a month, a quarter or a
;; year, in text: blocks as bars as tall as they are long, what overlaps side
;; by side.  The core draws it (`app.drawn'), so many columns wide; here it is
;; put in a window of its own, coloured, and kept as the list is.  It is a
;; second way to see the list and never the only one: nothing of it is said,
;; and it is shown only when asked for.

;;; Code:

(require 'lumenna)
(require 'text-property-search)

(defface lumenna-drawing-column '((t :inherit bold))
  "A column's title in a drawing: a day of the week."
  :group 'lumenna)

(defface lumenna-drawing-today '((t :inherit (bold underline)))
  "Today's title in a drawing."
  :group 'lumenna)

(defface lumenna-drawing-title '((t :inherit bold))
  "What a block or a day is called in a drawing."
  :group 'lumenna)

(defface lumenna-drawing-now '((t :inherit error))
  "The line for now in a drawing."
  :group 'lumenna)

(defface lumenna-drawing-held '((t :inherit region))
  "What stands for the list's line at point in a drawing."
  :group 'lumenna)

(defconst lumenna-drawing--beside 140
  "The fewest columns of a frame that has a drawing beside its list.")

(defconst lumenna-drawing--faces
  '(("quiet" . lumenna-quiet) ("column" . lumenna-drawing-column) ("today" . lumenna-drawing-today)
    ("title" . lumenna-drawing-title) ("faded" . lumenna-quiet) ("now" . lumenna-drawing-now))
  "The face of each look a part of a drawing can have; the rest have none.")

(defvar-local lumenna-drawing--source nil
  "The list's buffer this one draws.")

(defvar-local lumenna-drawing--shows nil
  "What is drawn: where it goes on to another, the window is scrolled again.")

(defvar-local lumenna-drawing--titles nil
  "The titles of its columns, if it has any, kept over it as it scrolls.")

(defvar-local lumenna-drawing--asked nil
  "The number of the last drawing asked for, so an older answer is passed over.")

(defvar lumenna-drawing--timer nil
  "What asks for the drawing again, once the turns under way are drawn.")

(defun lumenna-drawing--buffer ()
  "The buffer drawings are in, if there is one."
  (seq-find (lambda (buffer) (buffer-local-value 'lumenna-drawing--source buffer)) (buffer-list)))

(defun lumenna-drawing--window ()
  "The window a drawing is shown in, if one is."
  (when-let* ((buffer (lumenna-drawing--buffer))) (get-buffer-window buffer t)))

(defun lumenna-drawing--face (part)
  "The face of PART, a block's bar in its colour."
  (let ((swatch (plist-get part :swatch)))
    (if (and swatch (display-color-p))
        (list :foreground (lumenna--colour swatch))
      (cdr (assoc (plist-get part :look) lumenna-drawing--faces)))))

(defun lumenna-drawing--insert (row)
  "Insert ROW, its parts in their faces and carrying the rows they stand for."
  (let ((start (point)))
    (insert (plist-get row :text) "\n")
    (seq-doseq (part (plist-get row :parts))
      (let ((from (+ start (plist-get part :start))) (to (+ start (plist-get part :end)))
            (key (plist-get part :key)))
        (when-let* ((face (lumenna-drawing--face part))) (put-text-property from to 'face face))
        (unless (string-empty-p key)
          (add-text-properties from to (list 'lumenna-drawn key 'mouse-face 'highlight)))
        (when-let* ((block (plist-get part :block))) (put-text-property from to 'lumenna-block block))))))

(defun lumenna-drawing--draw (drawn)
  "Draw DRAWN, the core's, in this buffer, moving its window only to another day."
  (let* ((inhibit-read-only t)
         (window (get-buffer-window (current-buffer) t))
         (another (not (equal lumenna-drawing--shows (plist-get drawn :shows))))
         (open (1+ (or (plist-get drawn :open_at) 0)))
         (top (if another open (line-number-at-pos (if window (window-start window) (point-min)))))
         (was (if window (window-point window) (point)))
         (line (if another open (line-number-at-pos was)))
         (column (if another 0 (save-excursion (goto-char was) (current-column))))
         (at (lambda (line) (goto-char (point-min)) (forward-line (1- line)) (point))))
    (erase-buffer)
    (seq-do #'lumenna-drawing--insert (plist-get drawn :rows))
    (setq lumenna-drawing--shows (plist-get drawn :shows)
          lumenna-drawing--titles
          (when-let* ((titles (plist-get drawn :titles)))
            (with-temp-buffer
              (lumenna-drawing--insert titles)
              (buffer-substring (point-min) (1- (point-max))))))
    (when window (set-window-start window (funcall at top)))
    (funcall at line)
    (move-to-column column)
    (when window (set-window-point window (point)))
    (lumenna-drawing--hold)))

(defun lumenna-drawing--read ()
  "Ask for the drawing of the list shown beside it, and draw it as it comes."
  (setq lumenna-drawing--timer nil)
  (when-let* ((window (lumenna-drawing--window))
              (buffer (window-buffer window))
              (source (buffer-local-value 'lumenna-drawing--source buffer)))
    (if (not (buffer-live-p source))
        (lumenna-drawing--hide)
      (with-current-buffer buffer
        (let ((asked (1+ (or lumenna-drawing--asked 0))))
          (setq lumenna-drawing--asked asked)
          (jsonrpc-async-request
           (lumenna--connection) 'app.drawn
           (list :screen (buffer-local-value 'lumenna--screen source) :width (1- (window-body-width window)))
           :success-fn (lambda (drawn)
                         (when (and (buffer-live-p buffer) (eql asked (buffer-local-value 'lumenna-drawing--asked buffer)))
                           (with-current-buffer buffer (lumenna-drawing--draw drawn))))))))))

(defun lumenna-drawing--soon (&rest _)
  "Read the drawing again once what is under way is done."
  (when (and (lumenna-drawing--window) (not lumenna-drawing--timer))
    (setq lumenna-drawing--timer (run-at-time 0.05 nil #'lumenna-drawing--read))))

(defun lumenna-drawing--turned (turn)
  "Read the drawing again where TURN is of the list it is of."
  (when-let* ((buffer (lumenna-drawing--buffer))
              (source (buffer-local-value 'lumenna-drawing--source buffer))
              ((buffer-live-p source))
              ((eql (plist-get turn :screen) (buffer-local-value 'lumenna--screen source))))
    (lumenna-drawing--soon)))

(defun lumenna-drawing--parts (key)
  "Where in this buffer KEY, a row's, is drawn: a list of (START . END)."
  (save-excursion
    (goto-char (point-min))
    (let (parts match)
      (while (setq match (text-property-search-forward 'lumenna-drawn key t))
        (push (cons (prop-match-beginning match) (prop-match-end match)) parts))
      parts)))

(defun lumenna-drawing--held ()
  "The key of the list's line at point, a sitting's being its block's."
  (when-let* ((source lumenna-drawing--source)
              ((buffer-live-p source)))
    (with-current-buffer source
      (save-excursion
        (when-let* ((window (get-buffer-window source t))) (goto-char (window-point window)))
        (let ((row (lumenna--row-here)))
          (if-let* ((block (plist-get (plist-get row :block) :id)))
              (concat "block:" block)
            (lumenna--row-key row)))))))

(defun lumenna-drawing--titled (key titles)
  "Where in TITLES the title of KEY's column starts, if it has one.
By what the key says: the list's and the drawing's come in answers of their own."
  (let ((at 0))
    (while (and at (not (equal key (get-text-property at 'lumenna-drawn titles))))
      (setq at (next-single-property-change at 'lumenna-drawn titles)))
    at))

(defun lumenna-drawing--hold ()
  "Mark what stands for the line at point in the list.
A day of a week is marked by its title, not by everything on it."
  (when-let* ((buffer (lumenna-drawing--buffer)))
    (with-current-buffer buffer
      (let* ((key (lumenna-drawing--held))
             (titles (copy-sequence lumenna-drawing--titles))
             (titled (and key titles (lumenna-drawing--titled key titles))))
        (remove-overlays (point-min) (point-max) 'lumenna-drawing t)
        (when titled
          (add-face-text-property titled (next-single-property-change titled 'lumenna-drawn titles (length titles))
                                  'lumenna-drawing-held nil titles))
        (setq header-line-format
              (and titles (list (propertize " " 'display '(space :align-to 0)) (string-replace "%" "%%" titles))))
        (when (and key (not titled))
          (pcase-dolist (`(,start . ,end) (lumenna-drawing--parts key))
            (let ((overlay (make-overlay start end)))
              (overlay-put overlay 'lumenna-drawing t)
              (overlay-put overlay 'face 'lumenna-drawing-held))))))))

(defun lumenna-drawing--moved ()
  "Mark the line gone to, once a command has moved point in the list."
  (when (lumenna-drawing--window) (lumenna-drawing--hold)))

(defun lumenna-drawing-visit (&optional event)
  "Go to the line of the list that what is at point, or at EVENT, stands for."
  (interactive (list last-nonmenu-event))
  (when (mouse-event-p event) (mouse-set-point event))
  (let ((key (get-text-property (point) 'lumenna-drawn))
        (source lumenna-drawing--source))
    (if (not (and key (buffer-live-p source)))
        (lumenna--refusal :nothing_to_do)
      (pop-to-buffer source)
      ;; It may have gone, or be folded away, since this was drawn.
      (goto-char (or (lumenna--find key) (lumenna--refusal :nothing_to_do)))
      (lumenna-drawing--hold))))

(defun lumenna-drawing-open (event)
  "Open what is at EVENT, a double click, as RET on its line of the list does."
  (interactive "e")
  (lumenna-drawing-visit event)
  (lumenna-activate))

(defun lumenna-drawing-act (event)
  "Choose from a menu what is done to what is at EVENT, as on its line of the list."
  (interactive "e")
  (lumenna-drawing-visit event)
  (let ((actions (lumenna-actions)))
    (unless actions (lumenna--refusal :nothing_to_do))
    (when-let* ((title (or (plist-get (lumenna--row-here) :title) ""))
                (action (x-popup-menu event (list title (cons title (mapcar (lambda (a) (cons (plist-get a :title) a)) actions))))))
      (lumenna-act action (lumenna--row-here)))))

(defvar lumenna-drawing--pressed nil
  "The block the mouse button went down on, and its line: (BLOCK . LINE).
The drawing may be drawn again before the button is let go of.")

(defun lumenna-drawing-press (event)
  "Remember the block EVENT, the mouse button going down, is on, to drag it."
  (interactive "e")
  (let* ((from (event-start event)) (at (posn-point from)))
    (setq lumenna-drawing--pressed
          (with-current-buffer (window-buffer (posn-window from))
            (when-let* ((at) (block (get-text-property at 'lumenna-block))) (cons block (line-number-at-pos at)))))))

(defun lumenna-drawing-drag (event)
  "Move the block the button went down on to where EVENT, a drag, ended.
Dragged by its last line, it is its end that moves."
  (interactive "e")
  (let* ((from (event-start event)) (to (event-end event)) (window (posn-window from))
         (source (buffer-local-value 'lumenna-drawing--source (window-buffer window))))
    (when (and (eq window (posn-window to)) (posn-point to) (buffer-live-p source))
      (with-selected-window window
        (when-let* ((pressed lumenna-drawing--pressed)
                    ((eq t (lumenna-call "app.dragged" :screen (buffer-local-value 'lumenna--screen source) :block (car pressed)
                                         :row (1- (cdr pressed))
                                         :to (1- (line-number-at-pos (posn-point to)))))))
          ;; One that repeats asks which days, as its form does.
          (with-current-buffer source (lumenna--follow)))))))

(defun lumenna-drawing--hide ()
  "Put the drawing away."
  (when-let* ((buffer (lumenna-drawing--buffer)))
    (let ((source (buffer-local-value 'lumenna-drawing--source buffer)))
      (when (buffer-live-p source)
        (with-current-buffer source (remove-hook 'post-command-hook #'lumenna-drawing--moved t))))
    (remove-hook 'lumenna-turned-functions #'lumenna-drawing--turned)
    (when-let* ((window (get-buffer-window buffer t))) (ignore-errors (delete-window window)))
    (kill-buffer buffer)))

(defun lumenna-drawing-quit ()
  "Put the drawing away, and go back to its list."
  (interactive)
  (let ((source lumenna-drawing--source))
    (lumenna-drawing--hide)
    (when-let* (((buffer-live-p source)) (window (get-buffer-window source))) (select-window window))
    (message "%s" (lumenna-word :drawing_hidden))))

(defvar-keymap lumenna-drawing-mode-map
  :doc "Keys in a drawing."
  :parent special-mode-map
  "RET" #'lumenna-drawing-visit
  "<mouse-1>" #'lumenna-drawing-visit
  "<double-mouse-1>" #'lumenna-drawing-open
  "<mouse-3>" #'lumenna-drawing-act
  "<down-mouse-1>" #'lumenna-drawing-press
  "<drag-mouse-1>" #'lumenna-drawing-drag
  "V" #'lumenna-drawing-quit
  "q" #'lumenna-drawing-quit)

(define-derived-mode lumenna-drawing-mode special-mode "Lumenna Drawing"
  "A day, a week, a month, a quarter or a year drawn, beside its list.
RET, or a click, goes to the list's line for what is there; a double click
opens it, and the right button offers what can be done to it.  A block
dragged is moved, or by its last line made longer or shorter.

\\{lumenna-drawing-mode-map}"
  (setq-local truncate-lines t)
  (setq-local revert-buffer-function #'lumenna-drawing--soon)
  (add-hook 'window-size-change-functions #'lumenna-drawing--soon nil t))

;;;###autoload
(defun lumenna-drawing ()
  "Show this day, week, month, quarter or year drawn in text beside its list.
Again, put it away."
  (interactive)
  (let* ((source (current-buffer))
         (before (lumenna-drawing--buffer))
         (shown (and before (get-buffer-window before t) (eq source (buffer-local-value 'lumenna-drawing--source before)))))
    (when before (lumenna-drawing--hide))
    (if shown
        (message "%s" (lumenna-word :drawing_hidden))
      (add-hook 'post-command-hook #'lumenna-drawing--moved nil t)
      (add-hook 'lumenna-turned-functions #'lumenna-drawing--turned)
      (let ((buffer (get-buffer-create (lumenna--buffer-name (lumenna-word :drawing)))))
        (with-current-buffer buffer
          (lumenna-drawing-mode)
          (setq lumenna-drawing--source source))
        ;; Beside the list where the frame has room for the seven days of a week there, else under it.
        (display-buffer buffer `(display-buffer-in-side-window
                                 ,@(if (>= (frame-width) lumenna-drawing--beside)
                                       '((side . right) (window-width . 0.5))
                                     '((side . bottom) (window-height . 0.5))))))
      (lumenna-drawing--read)
      (message "%s" (lumenna-word :drawing_shown)))))

(provide 'lumenna-drawing)
;;; lumenna-drawing.el ends here
