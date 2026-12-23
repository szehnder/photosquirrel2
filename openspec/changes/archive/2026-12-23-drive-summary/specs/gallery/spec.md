## ADDED Requirements

### Requirement: Only on this drive filter
The Library SHALL be able to list exactly the photos of one source that its drive summary counts as only on that drive, every file of each, combined with its other filters. While the filter is set the filter bar SHALL show a chip that removes it. The Sources view's link SHALL open the Library with this filter and no other.

#### Scenario: Only on this drive lists those photos
- **WHEN** a source holds eight photos of which three are on another drive and one is in the library
- **THEN** the list for that source's filter is the other four, as many as its summary counts, and the list for a source with nothing only on it is empty

#### Scenario: Only on this drive opens the Library
- **WHEN** the link in a source's breakdown is used
- **THEN** the Library opens with that source's filter and no status or source filter, shows the chip, and removing the chip removes the filter
