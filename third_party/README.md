# Third-Party Dependencies

This directory contains shallow clones of external dependencies used in the Shookshmam PC project.

## LibreHardwareMonitor

- **Repository:** https://github.com/LibreHardwareMonitor/LibreHardwareMonitor.git
- **Commit Hash:** 9e2d677cefff5c614ecc38da88fbc447eb478e2a
- **License:** Mozilla Public License Version 2.0 (MPL 2.0)
- **License File:** LibreHardwareMonitor/LICENSE

LibreHardwareMonitor is a free hardware monitoring application for Windows. It provides access to hardware sensors including temperatures, fan speeds, voltages, and clock speeds.

## ADLX (AMD Display Library eXtension)

- **Repository:** https://github.com/GPUOpen-LibrariesAndSDKs/ADLX.git
- **Commit Hash:** 32b5a740d42295c5dfe9026b9f52683da0f3af91
- **License:** AMD ADLX SDK License Agreement
- **License File:** ADLX/ADLX SDK License Agreement.pdf

ADLX is AMD's low-level graphics library providing access to AMD GPU features, settings, and monitoring capabilities.

## Notes

- These are shallow clones (`--depth 1`) to minimize repository size
- Neither repository is integrated into the Cargo workspace
- License files are present in each repository's root directory
- These dependencies should be reviewed and updated as needed for compliance and compatibility
