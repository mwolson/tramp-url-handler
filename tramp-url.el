;;; tramp-url.el --- Dispatch tramp:// URLs in GNU Emacs -*- lexical-binding: t; -*-

;; Copyright (C) 2026 Michael Olson <mwolson@gnu.org>

;; Version: 0.1.0
;; Author: Michael Olson <mwolson@gnu.org>
;; Maintainer: Michael Olson <mwolson@gnu.org>
;; URL: https://github.com/mwolson/tramp-url-handler
;; SPDX-License-Identifier: GPL-3.0-or-later
;; Keywords: comm, convenience, files, tools
;; Package-Requires: ((emacs "29.1"))

;; This file is NOT part of GNU Emacs.

;; This program is free software; you can redistribute it and/or modify
;; it under the terms of the GNU General Public License as published by
;; the Free Software Foundation, either version 3 of the License, or
;; (at your option) any later version.

;; This program is distributed in the hope that it will be useful,
;; but WITHOUT ANY WARRANTY; without even the implied warranty of
;; MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
;; GNU General Public License for more details.

;; You should have received a copy of the GNU General Public License
;; along with this program.  If not, see <https://www.gnu.org/licenses/>.

;;; Commentary:

;; Emacs-side dispatcher for `tramp://<method>/[user@]<host>/<path>' URLs
;; opened by `tramp-open' (from tramp-url-handler).
;;
;; Quick start (`package-vc'):
;;
;;   (use-package tramp-url
;;     :vc (:url "https://github.com/mwolson/tramp-url-handler"
;;          :main-file "tramp-url.el")
;;     :defer t
;;     :custom
;;     (tramp-url-method-alist '(("ssh" . "rpc"))))
;;
;; To register the OS-level `tramp://' scheme handler from the installed
;; package directory, run `M-x tramp-url-install-os-handler' (or execute
;; `scripts/install' from a checkout).

;;; Code:

(require 'subr-x)

(declare-function magit-toplevel "magit-git" (&optional directory))
(declare-function magit-status-setup-buffer "magit-status" (&optional directory))

(defgroup tramp-url nil
  "Dispatch `tramp://' URLs in Emacs."
  :group 'tramp
  :prefix "tramp-url-")

;;;###autoload
(defcustom tramp-url-method-alist nil
  "Alist mapping TRAMP URL hostnames or methods to replacement TRAMP methods.
Each entry is (MATCH . NEW-METHOD).  A hostname match takes precedence
over a method match.  For example:
  \\='((\"ssh\" . \"rpc\"))         ; rewrite all ssh URLs to rpc
  \\='((\"esxi-lab\" . \"sshx\"))  ; rewrite only esxi-lab to sshx"
  :type '(alist :key-type string :value-type string)
  :group 'tramp-url)

;;;###autoload
(defcustom tramp-url-open-function #'tramp-url-open-default
  "Function called by `tramp-url-dispatch' to open a resolved TRAMP target.
Called with (TRAMP-PATH KIND LINE COLUMN)."
  :type 'function
  :group 'tramp-url)

(defun tramp-url-resolve-method (method host)
  "Return the effective TRAMP method for METHOD and HOST."
  (or (cdr (assoc host tramp-url-method-alist))
      (cdr (assoc method tramp-url-method-alist))
      method))

(defun tramp-url-open-default (target &optional kind line column)
  "Default opener for `tramp-url-dispatch'.
Opens files with `find-file' (jumping to optional LINE and COLUMN),
and directories with `magit-status' when inside a Git repo or `dired'."
  (if (equal kind "file")
      (progn
        (find-file target)
        (when line
          (goto-char (point-min))
          (forward-line (1- line))
          (when column
            (move-to-column (1- column)))))
    (cond
     ((not (file-directory-p target)) (find-file target))
     ((and (require 'magit nil t)
           (fboundp 'magit-toplevel)
           (fboundp 'magit-status-setup-buffer)
           (magit-toplevel target))
      (magit-status-setup-buffer target))
     (t (dired target)))))

;;;###autoload
(defun tramp-url-dispatch (method user host path &optional kind line column)
  "Dispatch a `tramp://METHOD/[USER@]HOST/PATH' URL using Emacs config.
Applies `tramp-url-method-alist' and delegates to `tramp-url-open-function'.
Optional KIND is \"file\" or \"dir\", and LINE/COLUMN are 1-based integers."
  (select-frame-set-input-focus (selected-frame))
  (let* ((effective-method (tramp-url-resolve-method method host))
         (authority (if (and user (not (string-empty-p user)))
                        (concat user "@" host)
                      host))
         (target (format "/%s:%s:%s" effective-method authority path)))
    (funcall tramp-url-open-function target kind line column)))

;;;###autoload
(defun tramp-url-install-os-handler ()
  "Register the OS-level `tramp://' URL scheme handler.
Prefers an installed `tramp-open' binary on `exec-path' (running
`tramp-open --install-handler'), falling back to building from source
via `scripts/install' in the installed package directory."
  (interactive)
  (let* ((bin (executable-find "tramp-open"))
         (cmd (if bin
                  (list bin "--install-handler")
                (let* ((lib (or (locate-library "tramp-url")
                                (user-error "Cannot locate `tramp-url' library directory")))
                       (script (expand-file-name "scripts/install" (file-name-directory lib))))
                  (unless (file-executable-p script)
                    (user-error "Neither `tramp-open' nor executable %s found" script))
                  (list script))))
         (buf (get-buffer-create "*tramp-url-install*"))
         (status (with-current-buffer buf
                   (erase-buffer)
                   (apply #'call-process (car cmd) nil t t (cdr cmd))))
         (output (string-trim (with-current-buffer buf (buffer-string)))))
    (if (zerop status)
        (message "%s"
                 (if (string-empty-p output)
                     "tramp-url: OS handler already up to date"
                   (format "tramp-url: %s" output)))
      (display-buffer buf)
      (user-error "tramp-url: installer exited with status %d" status))))

(provide 'tramp-url)

;;; tramp-url.el ends here
