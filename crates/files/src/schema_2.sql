-- Indic vowel signs and viramas are part of words: without this, आशा is indexed as आश.
CREATE VIRTUAL TABLE files_fts_new USING fts5(file_id UNINDEXED, workspace_id UNINDEXED, path, body, tokenize='unicode61 remove_diacritics 2 tokenchars ''ऀँंःऺऻ़ािीुूृॄॅॆेैॉॊोौ्ॎॏ॒॑॓॔ॕॖॗॢॣঁংঃ়ািীুূৃৄেৈোৌ্ৗৢৣ৾ਁਂਃ਼ਾਿੀੁੂੇੈੋੌ੍ੑੰੱੵઁંઃ઼ાિીુૂૃૄૅેૈૉોૌ્ૢૣૺૻૼ૽૾૿ଁଂଃ଼ାିୀୁୂୃୄେୈୋୌ୍୕ୖୗୢୣஂாிீுூெேைொோௌ்ௗఀఁంఃఄాిీుూృౄెేైొోౌ్ౕౖౢౣಁಂಃ಼ಾಿೀುೂೃೄೆೇೈೊೋೌ್ೕೖೢೣഀഁംഃ഻഼ാിീുൂൃൄെേൈൊോൌ്ൗൢൣඁංඃ්ාැෑිීුූෘෙේෛොෝෞෟෲෳ''');
INSERT INTO files_fts_new(file_id, workspace_id, path, body) SELECT file_id, workspace_id, path, body FROM files_fts;
DROP TABLE files_fts;
ALTER TABLE files_fts_new RENAME TO files_fts;
