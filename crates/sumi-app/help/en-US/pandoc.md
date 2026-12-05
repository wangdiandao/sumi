# Install and Use Pandoc

Sumi exports HTML, PDF and images by itself. Other formats — such as Word (`.docx`), OpenDocument, RTF, EPUB, LaTeX and reStructuredText — and importing them go through [Pandoc](https://pandoc.org), which Sumi does not bundle.

## Install

1. Download Pandoc 2.0 or newer from <https://pandoc.org/installing.html>.
2. Run the installer, or unpack it into a folder of your choice.
3. Restart Sumi so it can find `pandoc` on your `PATH`.

## Use

- Choose a Pandoc format when exporting; Sumi converts the document and runs Pandoc with arguments, never through a shell.
- Importing converts a supported file into a new Markdown document.

If a conversion fails, the message includes Pandoc's own error output.
