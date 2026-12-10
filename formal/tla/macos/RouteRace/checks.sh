cargo test --offline --locked --manifest-path server/xiaodai-core/Cargo.toml --test fixture_replay
server_tests \
    brain::offline_e2e_tests::first_token_wins_the_route_race_and_the_loser_is_cancelled \
    brain::offline_e2e_tests::failed_and_hung_routes_fail_over_to_a_healthy_one \
    brain::offline_e2e_tests::staggered_routes_start_the_backup_only_after_the_first_token_timeout \
    brain::offline_e2e_tests::a_stream_cut_after_the_first_token_escalates_instead_of_speaking_half_an_answer
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/routerace-staggered" -config "$twin/Staggered.cfg" "$twin/RouteRace.tla"
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/routerace-leak" -config "$twin/MissingLoserCancel.cfg" \
    "$twin/RouteRace.tla" > "$scratch/routerace-leak.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant NoLeakAfterEnd is violated' "$scratch/routerace-leak.log"; then
    cat "$scratch/routerace-leak.log"
    exit 1
fi
echo 'Expected missing-loser-cancel counterexample reproduced'
