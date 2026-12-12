# Infer the closing edge when it exists

Aligning a point with the start of a profile does not commit to closing it. An early axis constraint becomes attached to the next line if the user keeps drawing. Defer the closing inference to the final profile, keeping the editable draft independent.
