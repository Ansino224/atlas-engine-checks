//! Error registry for the `AUDIO` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_WAV = "AUDIO", 1, Content, Error, "The sound {name} is not a readable WAV file: {reason}", "Export the sound again as a RIFF WAVE file with its fmt chunk before its data chunk; a cut or damaged file cannot be read.";
    UNSUPPORTED_WAV = "AUDIO", 2, Content, Error, "The sound {name} is {what}, which the WAV reader does not decode", "Export it as 8, 16, 24 or 32-bit PCM, 32-bit float or IMA ADPCM, mono or stereo, at 8000 to 192000 Hz.";
    INVALID_VALUE = "AUDIO", 3, Usage, Error, "The audio value {what} is {value}, which is not finite or out of range", "Gains are finite and not negative, a pan is between -1 and 1, a range is above the minimum distance, a sample rate is 8000 to 192000 Hz and the voice budgets are at least 1.";
    UNKNOWN_VOICE = "AUDIO", 4, Usage, Error, "Voice {id} is not playing in this mixer", "The voice ended, was stopped or was stolen by the voice budget; check is_playing before changing it.";
    UNKNOWN_NAME = "AUDIO", 5, Content, Error, "`{name}` is not a {what}; the known ones are: {known}", "Write one of the listed names: the bus of an AudioSource is effects, music or master.";
    BAD_SOUND_PATH = "AUDIO", 6, Content, Error, "The sound path `{path}` must be relative to the project and stay inside it", "Write the path from the project folder with forward slashes, for example sounds/door.wav, without .. or a drive.";
    SOUND_IO = "AUDIO", 7, Environment, Error, "Could not read the sound {path}: {reason}", "Check that the file exists and is readable.";
    DEVICE = "AUDIO", 8, Environment, Error, "The audio device could not be used: {reason}", "Check that a sound output is connected and enabled; a run without one plays into the null output.";
    BAD_QOA = "AUDIO", 9, Content, Error, "The sound {name} is not a readable QOA file: {reason}", "Export the sound again as QOA (Quite OK Audio); a cut or damaged file cannot be read.";
    BAD_OGG = "AUDIO", 10, Content, Error, "The sound {name} is not a readable Ogg file: {reason}", "Export the sound again as Ogg Vorbis; a page whose checksum does not match was damaged after it was written.";
    BAD_VORBIS = "AUDIO", 11, Content, Error, "The Vorbis stream of {name} cannot be decoded: {reason}", "Export the sound again with a Vorbis I encoder such as libvorbis; a cut or damaged stream cannot be read.";
    UNSUPPORTED_SOUND = "AUDIO", 12, Content, Error, "The sound {name} is {what}, which the decoders do not read", "Export it as WAV (PCM, float or IMA ADPCM), QOA or Ogg Vorbis, mono or stereo, at 8000 to 192000 Hz.";
    BAD_SOUND_ASSET = "AUDIO", 13, Content, Error, "The sound asset {path} is not valid at {field}: {reason}", "Write the field as the reason says; docs/modules/atlas-audio.md lists the fields of a sound_asset document.";
    BAD_SOUND_SETTINGS = "AUDIO", 14, Content, Error, "The import settings of the sound {name} do not fit it: {reason}", "Change the sound block of the settings document beside the sound: a trim, the fades and the loop points are inside the sound, and gain_db is -60 to 24.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
