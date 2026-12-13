server_tests brain::flow::tests:: brain::luna_tools::tests::stale_goodbye_proposal brain::luna_tools::tests::tool_scope_and_parameters
result=0
java -Xmx512m -cp "$jar" tlc2.TLC -workers 1 -metadir "$scratch/old-proposal" \
    -config "$twin/UncheckedProposal.cfg" "$twin/ConversationClose.tla" > "$scratch/old-proposal.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -q "Invariant OnlyFarewellsClose is violated" "$scratch/old-proposal.log"; then
    cat "$scratch/old-proposal.log"
    exit 1
fi
echo "Reproduced unchecked end-conversation proposal"
