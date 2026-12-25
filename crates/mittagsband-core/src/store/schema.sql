CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY CHECK(version=1));
INSERT INTO schema_migrations VALUES(1);
CREATE TABLE school_years(start_year INTEGER PRIMARY KEY CHECK(start_year BETWEEN 1000 AND 9998));
CREATE TRIGGER immutable_start_year BEFORE UPDATE OF start_year ON school_years
WHEN OLD.start_year!=NEW.start_year BEGIN SELECT RAISE(ABORT,'Schuljahresbeginn ist unveränderlich'); END;
CREATE TABLE students(id TEXT PRIMARY KEY,first_name TEXT NOT NULL,last_name TEXT NOT NULL,gender TEXT NOT NULL);
CREATE TABLE student_attributes(
 student_id TEXT NOT NULL REFERENCES students(id) ON DELETE CASCADE,
 name TEXT NOT NULL,value_json TEXT NOT NULL CHECK(json_valid(value_json)),PRIMARY KEY(student_id,name));
CREATE TABLE student_years(
 start_year INTEGER NOT NULL REFERENCES school_years(start_year) ON DELETE CASCADE,
 student_id TEXT NOT NULL REFERENCES students(id),grade INTEGER NOT NULL CHECK(grade BETWEEN 1 AND 10),
 home_group TEXT NOT NULL,
 status INTEGER NOT NULL CHECK(typeof(status)='integer' AND status IN(1,2,3)),PRIMARY KEY(start_year,student_id));
CREATE TABLE student_year_attributes(
 start_year INTEGER NOT NULL,student_id TEXT NOT NULL,name TEXT NOT NULL,
 value_json TEXT NOT NULL CHECK(json_valid(value_json)),PRIMARY KEY(start_year,student_id,name),
 FOREIGN KEY(start_year,student_id) REFERENCES student_years(start_year,student_id) ON DELETE CASCADE);
CREATE TABLE periods(
 id TEXT PRIMARY KEY,start_year INTEGER NOT NULL REFERENCES school_years(start_year) ON DELETE CASCADE,
 name TEXT NOT NULL,start_date TEXT NOT NULL,end_date TEXT NOT NULL,max_wishes INTEGER NOT NULL CHECK(max_wishes>=1),
 UNIQUE(id,start_year),CHECK(start_date<=end_date),
 CHECK(start_date>=printf('%04d-01-01',start_year) AND end_date<=printf('%04d-12-31',start_year+1)));
CREATE TRIGGER periods_overlap_insert BEFORE INSERT ON periods
WHEN EXISTS(SELECT 1 FROM periods WHERE start_date<=NEW.end_date AND end_date>=NEW.start_date)
BEGIN SELECT RAISE(ABORT,'Perioden überlappen sich'); END;
CREATE TRIGGER periods_overlap_update BEFORE UPDATE OF start_date,end_date ON periods
WHEN EXISTS(SELECT 1 FROM periods WHERE id!=OLD.id AND start_date<=NEW.end_date AND end_date>=NEW.start_date)
BEGIN SELECT RAISE(ABORT,'Perioden überlappen sich'); END;
CREATE TABLE period_scores(period_id TEXT NOT NULL REFERENCES periods(id) ON DELETE CASCADE,
 position INTEGER NOT NULL CHECK(position>=0),score TEXT NOT NULL,PRIMARY KEY(period_id,position));
CREATE TABLE participations(
 period_id TEXT NOT NULL,start_year INTEGER NOT NULL,student_id TEXT NOT NULL,PRIMARY KEY(period_id,student_id),
 FOREIGN KEY(period_id,start_year) REFERENCES periods(id,start_year) ON DELETE CASCADE,
 FOREIGN KEY(start_year,student_id) REFERENCES student_years(start_year,student_id));
CREATE TABLE courses(id TEXT PRIMARY KEY,name TEXT NOT NULL UNIQUE,leader TEXT NOT NULL);
CREATE TABLE course_aliases(alias_id TEXT PRIMARY KEY,course_id TEXT NOT NULL REFERENCES courses(id));
CREATE TABLE days(id TEXT PRIMARY KEY,period_id TEXT NOT NULL REFERENCES periods(id) ON DELETE CASCADE,
 weekday INTEGER NOT NULL CHECK(weekday BETWEEN 1 AND 7),UNIQUE(period_id,weekday),UNIQUE(id,period_id));
CREATE TABLE offers(id TEXT PRIMARY KEY,day_id TEXT NOT NULL REFERENCES days(id) ON DELETE CASCADE,
 course_id TEXT NOT NULL REFERENCES courses(id),variant TEXT NOT NULL,UNIQUE(id,day_id));
CREATE TABLE restrictions(
 offer_id TEXT NOT NULL REFERENCES offers(id) ON DELETE CASCADE,
 type TEXT NOT NULL CHECK(type IN('max_participants','grades','genders','attribute')),
 attribute TEXT NOT NULL DEFAULT '',max_participants INTEGER,value_json TEXT CHECK(value_json IS NULL OR json_valid(value_json)),
 PRIMARY KEY(offer_id,type,attribute),
 CHECK((type='attribute' AND attribute!='' AND value_json IS NOT NULL AND max_participants IS NULL) OR
 (type='max_participants' AND attribute='' AND max_participants BETWEEN 0 AND 1000000000 AND max_participants IS NOT NULL AND value_json IS NULL) OR
 (type IN('grades','genders') AND attribute='' AND max_participants IS NULL AND value_json IS NULL)));
CREATE TABLE restriction_grades(offer_id TEXT NOT NULL,type TEXT NOT NULL DEFAULT 'grades' CHECK(type='grades'),
 attribute TEXT NOT NULL DEFAULT '' CHECK(attribute=''),position INTEGER NOT NULL CHECK(position>=0),
 grade INTEGER NOT NULL CHECK(grade BETWEEN 1 AND 10),PRIMARY KEY(offer_id,position),
 FOREIGN KEY(offer_id,type,attribute) REFERENCES restrictions(offer_id,type,attribute) ON DELETE CASCADE);
CREATE TABLE restriction_genders(offer_id TEXT NOT NULL,type TEXT NOT NULL DEFAULT 'genders' CHECK(type='genders'),
 attribute TEXT NOT NULL DEFAULT '' CHECK(attribute=''),position INTEGER NOT NULL CHECK(position>=0),
 gender TEXT NOT NULL,PRIMARY KEY(offer_id,position),
 FOREIGN KEY(offer_id,type,attribute) REFERENCES restrictions(offer_id,type,attribute) ON DELETE CASCADE);
CREATE TABLE wishes(student_id TEXT NOT NULL,day_id TEXT NOT NULL,period_id TEXT NOT NULL,
 priority INTEGER NOT NULL CHECK(priority>=1),offer_id TEXT NOT NULL,
 PRIMARY KEY(student_id,day_id,priority),UNIQUE(student_id,day_id,offer_id),
 FOREIGN KEY(period_id,student_id) REFERENCES participations(period_id,student_id) ON DELETE CASCADE,
 FOREIGN KEY(day_id,period_id) REFERENCES days(id,period_id) ON DELETE CASCADE,
 FOREIGN KEY(offer_id,day_id) REFERENCES offers(id,day_id) ON DELETE CASCADE);
CREATE TABLE allocations(student_id TEXT NOT NULL,day_id TEXT NOT NULL,period_id TEXT NOT NULL,offer_id TEXT NOT NULL,
 priority INTEGER CHECK(priority>=1),score TEXT NOT NULL,
 PRIMARY KEY(student_id,day_id),
 FOREIGN KEY(period_id,student_id) REFERENCES participations(period_id,student_id) ON DELETE CASCADE,
 FOREIGN KEY(day_id,period_id) REFERENCES days(id,period_id) ON DELETE CASCADE,
 FOREIGN KEY(offer_id,day_id) REFERENCES offers(id,day_id) ON DELETE CASCADE);
CREATE TABLE period_results(student_id TEXT NOT NULL,period_id TEXT NOT NULL,score TEXT NOT NULL,
 PRIMARY KEY(student_id,period_id),
 FOREIGN KEY(period_id,student_id) REFERENCES participations(period_id,student_id) ON DELETE CASCADE);
CREATE TABLE allocation_runs(
    period_id TEXT PRIMARY KEY REFERENCES periods(id) ON DELETE CASCADE,
    objective_policy TEXT NOT NULL CHECK(objective_policy='coverage-history-score-v2'),
    result_state TEXT NOT NULL CHECK(result_state IN ('valid','stale')),
    max_wishes INTEGER NOT NULL CHECK(max_wishes>=1),
    status TEXT NOT NULL CHECK(status IN ('optimal','feasible')),
    timed_out INTEGER NOT NULL CHECK(timed_out IN (0,1)),
    students_without_fulfilled_wish INTEGER NOT NULL CHECK(students_without_fulfilled_wish>=0),
    total_score TEXT NOT NULL,
    weighted_fairness TEXT NOT NULL
);
CREATE TABLE allocation_run_scores(
    period_id TEXT NOT NULL REFERENCES allocation_runs(period_id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position>=0),
    score TEXT NOT NULL,
    PRIMARY KEY(period_id,position)
);
CREATE TABLE allocation_run_proven_stages(
    period_id TEXT NOT NULL REFERENCES allocation_runs(period_id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 2),
    stage INTEGER NOT NULL CHECK(stage BETWEEN 1 AND 3),
    PRIMARY KEY(period_id,position)
);
CREATE TABLE allocation_run_stage_statuses(
    period_id TEXT NOT NULL REFERENCES allocation_runs(period_id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 2),
    status TEXT NOT NULL,
    PRIMARY KEY(period_id,position)
);
CREATE TABLE allocation_run_history(
    period_id TEXT NOT NULL REFERENCES allocation_runs(period_id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position>=0),
    -- Historical evidence keeps the original cohort, including removed students.
    student_id TEXT NOT NULL REFERENCES students(id),
    mean TEXT,
    weight TEXT NOT NULL,
    PRIMARY KEY(period_id,position),
    UNIQUE(period_id,student_id)
);
